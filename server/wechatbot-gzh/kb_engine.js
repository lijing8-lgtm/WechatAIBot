// kb_engine.js (契约 docs/gzh-p1-contract-20260930.md §7): KB 关键词路检索器 —— src-tauri/src/kb_matcher.rs 逐判据 JS 移植, 零依赖 CJS
//   真值 = kb_matcher.rs 全文, 以下所有行号引用均指该文件; 判据阈值一律照搬, 不自创。
//   只移植关键词路: A40 embedding 双路 (L146-178) 不做; find_best (L270-279) 的 min_score 过滤留给调用方(桥)。
//   检索顺序 = score_entry (L186-267): 关键词命中(L189-212) → 精确(L214-224) → 模糊(L226-244) → 覆盖度(L246-264), 任一层首个命中即返回。
//   归一化对齐 Rust: 包含类匹配/覆盖度用 to_lowercase 全量小写 (L196/L231-233/L250-253);
//     精确匹配用 eq_ignore_ascii_case 只折 ASCII 大小写 (L216), 非 ASCII 字母大小写不同不算相等 (如 Ω≠ω);
//     trim 只在入口裁消息首尾空白一次 (L134/L187)。
//   同分排序 = 分数降序 → priority 降序 → 原顺序稳定。注: Rust L143 仅分数降序(sort_by 本身 stable,
//     同分保持条目原序)且 KbEntry 无 priority 字段; priority 次键是契约§7 新增("同分 priority 高者先"),
//     全部条目不带 priority 时退化为与 Rust 完全一致的行为。
const KB_CONSTANTS = Object.freeze({
  KEYWORD_THRESHOLD: 0.6,      // L10 老板拍板默认 0.6 —— score_entry 未引用(调用方闸值), 随源导出对齐常量名
  FUZZY_THRESHOLD: 0.5,        // L13 模糊匹配阈值 —— 同上, score_entry 未引用(模糊层不设分闸), 导出对齐
  KEYWORD_BASE_SCORE: 0.9,     // L16 关键词命中基础分 (8/15 03:00+ 拍板: 强匹配直接采用)
  KEYWORD_SHORT_SCORE: 1.0,    // L27 短消息纯关键词命中分 (msg 字数 <= kw 字数*2, L199)
  EXACT_SCORE: 1.0,            // L30 精确匹配分 (整句相等, L216-222)
  FUZZY_BASE_SCORE: 0.5,       // L33 模糊基础分 (子串包含, 分 = 0.5 + 0.3*ratio, L239)
  FUZZY_RATIO_WEIGHT: 0.3,     // L36 模糊长度比权重 (ratio = min/max 字数, L234-236)
  COVERAGE_MIN: 0.34,          // L39 A7-1(老板 9/2 拍板) 最低覆盖率; 1/3≈0.3333 恰好挡在门外, 2/4=0.5 起收
  COVERAGE_BASE_SCORE: 0.3,    // L41 覆盖度基础分 (0.3 + 0.5*1.0 = 0.8 顶, 仍 < 0.85 → 只进 InPrompt 不照搬)
  COVERAGE_WEIGHT: 0.5,        // L43 覆盖度权重
  // L21-24 v5.9.9 纯疑问词关键词黑名单 (9/18 语音"最低温度是多少呢"被无关条目 0.90 强命中的教训):
  //   只拦整词等值 (关键词恰好 == 表内词), 带话题的组合词("多少钱"/"怎么卖")照常命中
  GENERIC_QUESTION_KEYWORDS: Object.freeze([
    "多少", "几个", "多大", "多久", "什么", "为什么", "为啥",
    "怎么", "怎么样", "怎么办", "哪个", "哪些", "几点",
  ]),
});
const GENERIC_QUESTION_SET = new Set(KB_CONSTANTS.GENERIC_QUESTION_KEYWORDS);
const K = KB_CONSTANTS;

// ── 字符级判据小工具: 逐一复刻 Rust char 方法, 不用 JS 近似品顶替 ──────────────────
// Rust 计"字数"处 (L199/L228/L234) 都是 chars().count() = Unicode 码点数, JS .length 是 UTF-16 码元数, 必须换算
function cpLen(s) {
  let n = 0;
  for (const _ of s) n++;
  return n;
}
function isAsciiDigit(c) { const o = c.charCodeAt(0); return o >= 48 && o <= 57; }               // char::is_ascii_digit
function isAsciiAlnum(c) { const o = c.charCodeAt(0); return isAsciiDigit(c) || (o >= 97 && o <= 122) || (o >= 65 && o <= 90); } // is_ascii_alphanumeric
// char::is_ascii_punctuation 的 std 定义即四个码点区间: !..=/ :..=@ [..=` {..=~ (含 @ _ 等), 逐区间复刻
function isAsciiPunct(c) { const o = c.charCodeAt(0); return (o >= 33 && o <= 47) || (o >= 58 && o <= 64) || (o >= 91 && o <= 96) || (o >= 123 && o <= 126); }
// char::is_whitespace = Unicode White_Space 属性全集 (含 U+0085/U+3000 等; 不含 JS \s 里的 U+FEFF)
function isRustWs(c) { const p = c.codePointAt(0); return (p >= 9 && p <= 13) || p === 32 || p === 0x85 || p === 0xa0 || p === 0x1680 || (p >= 0x2000 && p <= 0x200a) || p === 0x2028 || p === 0x2029 || p === 0x202f || p === 0x205f || p === 0x3000; }
// eq_ignore_ascii_case (L216): 长度相等且逐码元相等(A-F 折 a-f), 非 ASCII 一律原样比对 —— 不用 toLowerCase 近似
function eqIgnoreAsciiCase(a, b) {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    let ca = a.charCodeAt(i), cb = b.charCodeAt(i);
    if (ca >= 65 && ca <= 90) ca += 32;
    if (cb >= 65 && cb <= 90) cb += 32;
    if (ca !== cb) return false;
  }
  return true;
}

// ── coverage_units (L48-70): 拆检索单元 = A7-1 覆盖度匹配的分词器 ─────────────────
// 连续 ASCII 字母/数字为一个单元 ('.' 仅当前 buf 以数字结尾才并入, 如 5.3), 其余非空白字符逐字;
// STOP 虚词 (L49 原文逐字照搬) 与 ASCII 标点不生成单元 (否则"是什么"的 是/什/么 到处误命中)
const COVERAGE_STOP = "的是了吗呢啊吧呀是什么怎有个在这那我你他她它们不要会能就都也还很对把被让给上下着过与和之其为可以什么怎么哪";
function coverageUnits(msg) {
  const s = msg.toLowerCase(); // L50: Rust str::to_lowercase 全量 Unicode 折叠, JS toLowerCase 对齐
  const units = [];
  let buf = "";
  for (const c of s) { // 码点迭代, 对应 Rust chars()
    if (isAsciiAlnum(c) || (c === "." && buf.length > 0 && isAsciiDigit(buf[buf.length - 1]))) {
      buf += c; // L54-55
    } else {
      if (buf.length > 0) { units.push(buf); buf = ""; } // L57-59
      if (!isRustWs(c) && !isAsciiPunct(c) && !COVERAGE_STOP.includes(c)) units.push(c); // L60-63: 中文实词字逐字入单元
    }
  }
  if (buf.length > 0) units.push(buf); // L66-68
  return units;
}

// ── keywords 解析 ─────────────────────────────────────────────────────────────
// Rust L191: 字符串按 ASCII ',' 切 + trim + 去空。契约§1 规定 Keywords 列为"逗号/空格分隔"、§4 快照给桥的 kb
// 已是数组 → 字符串形态在此放宽为 [,，\s]+ 切分(中英逗号/空白), 是 Rust 的超集: 输入只用 ASCII ',' 时行为逐字节一致。
// 数组形态 = 桥已解析, 元素不再二次切分 (英文多词关键词 "after sale" 整体保留), 只做 trim + 去空。
function parseKeywords(raw) {
  let parts;
  if (Array.isArray(raw)) parts = raw.map((x) => String(x));
  else if (raw === null || raw === undefined) parts = [];
  else parts = String(raw).split(/[,，\s]+/);
  return parts.map((s) => s.trim()).filter((s) => s.length > 0);
}

// ── score_entry (L186-267): 单条评分, 四层顺序 = 关键词 → 精确 → 模糊 → 覆盖度 ──────
// 返回 {score, reason} 或 null; reason 映射: KeywordHit 按是否短消息分 "short"/"keyword" (Rust 用分值区分,
// 契约输出 reason 枚举要求把这条判据显式化), ExactMatch→"exact", FuzzyMatch→"fuzzy", CoverageMatch→"coverage"
function scoreEntry(entry, userMessage) {
  const msg = userMessage.trim(); // L187
  if (msg === "") return null;    // Rust 在 search 入口已拦空消息(L134); 此处防御性等价, 不影响调用方可见行为
  const qText = entry.q === null || entry.q === undefined ? "" : String(entry.q);
  const msgLower = msg.toLowerCase();

  // 1) 关键词命中 (L189-212, 8/15 02:56+ 老板拍板优先)
  for (const kw of parseKeywords(entry.keywords)) {
    if (GENERIC_QUESTION_SET.has(kw)) continue; // L193 v5.9.9: 纯疑问词整词等值不给强匹配 (9/18 教训)
    if (msgLower.includes(kw.toLowerCase())) {  // L196
      // L199: 短消息纯命中 msg字数 <= kw字数*2 → 1.0, 否则 0.9 —— 首个命中即返回(L204), 后面的关键词不再看
      const short = cpLen(msg) <= cpLen(kw) * 2;
      return { score: short ? K.KEYWORD_SHORT_SCORE : K.KEYWORD_BASE_SCORE, reason: short ? "short" : "keyword" };
    }
  }

  // 问题列按 '|' 切多问法 (L215/L227): trim + 去空; 精确层(L214-224)和模糊层(L226-244)共用
  const questions = qText.split("|").map((s) => s.trim()).filter((s) => s.length > 0);

  // 2) 精确匹配 (L214-224): 整句相等, ASCII 大小写无关 (eq_ignore_ascii_case, 非 ASCII 不折)
  for (const q of questions) {
    if (eqIgnoreAsciiCase(msg, q)) {
      return { score: K.EXACT_SCORE, reason: "exact" };
    }
  }

  // 3) 模糊匹配 (L226-244): 子串包含(任一方向), 问法 <3 字跳过(L228, 防 "ab" 这类到处包含);
  //    分 = FUZZY_BASE_SCORE + FUZZY_RATIO_WEIGHT * (min/max 字数比) (L234-239), 不设分闸直接收
  for (const q of questions) {
    if (cpLen(q) < 3) continue;
    const qLower = q.toLowerCase();
    if (msgLower.includes(qLower) || qLower.includes(msgLower)) {
      const mq = cpLen(msg), qq = cpLen(q);
      const ratio = Math.min(mq, qq) / Math.max(mq, qq);
      return { score: K.FUZZY_BASE_SCORE + K.FUZZY_RATIO_WEIGHT * ratio, reason: "fuzzy" };
    }
  }

  // 4) 覆盖度匹配 (L246-264, A7-1 老板 9/2 拍板): 消息检索单元在 (问题 + ref_text) 里出现的比例;
  //    单元数 <2 不启用(L252); coverage >= COVERAGE_MIN(0.34) 才收(L256); 分 = 0.3 + 0.5*coverage, 顶 0.8 (L259/L41-43)
  const units = coverageUnits(msg);
  if (units.length >= 2) {
    // L253 format!("{} {}", question, ref_text): 契约§4 快照条目无 ref_text 字段, 缺省空串 → 等价 "问题 + 空格";
    //   若上游(如上传素材链路)传了 ref_text 则一并进 haystack, 保持 Rust 桥接语义
    const refText = entry.ref_text === null || entry.ref_text === undefined ? "" : String(entry.ref_text);
    const hay = (qText + " " + refText).toLowerCase();
    let hit = 0;
    for (const u of units) { if (hay.includes(u)) hit++; }
    const coverage = hit / units.length;
    if (coverage >= K.COVERAGE_MIN) {
      return { score: K.COVERAGE_BASE_SCORE + K.COVERAGE_WEIGHT * coverage, reason: "coverage" };
    }
  }

  return null; // L266 None
}

// ── search (L133-144 关键词段 + truncate): 全表评分 → 同分排序 → 截 topK ────────────
// 空消息(含全空白)直接返 [] (L134-136); topK 缺省 3 (契约§7); embedding 双路合并(L146-178)不移植
function searchKb(entries, message, topK) {
  if (typeof message !== "string" || message.trim() === "") return []; // L134 注: JS trim 裁 U+FEFF 不裁 U+0085, 微信文本无此形态
  if (!Array.isArray(entries)) return [];
  let k = topK;
  if (typeof k !== "number" || !Number.isFinite(k)) k = 3; // 契约§7 默认 topK=3
  k = Math.max(0, Math.trunc(k));
  const results = [];
  for (let idx = 0; idx < entries.length; idx++) {
    const entry = entries[idx] || {};
    const scored = scoreEntry(entry, message);
    if (!scored) continue; // L139 无命中条目不进结果
    const prio = Number.isFinite(Number(entry.priority)) ? Number(entry.priority) : 0; // 契约§1 Priority 预留, Rust 无此字段→缺省 0
    results.push({
      q: entry.q === null || entry.q === undefined ? "" : entry.q,
      a: entry.a === null || entry.a === undefined ? "" : entry.a,
      keywords: entry.keywords, // 原样回带 (Rust L205 entry.clone() 语义)
      score: scored.score,
      reason: scored.reason,
      _prio: prio,
      _idx: idx,
    });
  }
  // L143 sort_by(分降序) 稳定 + 契约§7 "同分 priority 高者先": 分数 → priority → 原序, 三级显式排, 不依赖引擎稳定性
  results.sort((x, y) => {
    if (x.score !== y.score) return y.score - x.score;
    if (x._prio !== y._prio) return y._prio - x._prio;
    return x._idx - y._idx;
  });
  return results.slice(0, k).map((r) => ({ q: r.q, a: r.a, keywords: r.keywords, score: r.score, reason: r.reason })); // L144 truncate
}

module.exports = { searchKb, KB_CONSTANTS };
