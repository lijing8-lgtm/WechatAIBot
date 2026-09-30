// kb_engine.test.cjs —— kb_engine.js 判据级测试, 零依赖直跑: node kb_engine.test.cjs
// 用例出处: src-tauri/src/kb_matcher.rs #[test] 模块 (L288-386) 判据级全搬 + 源码判据边界值补钉
//   (覆盖度/模糊/q<3 门在 Rust test 模块没有对应用例, 按 score_entry L226-264 源码语义补)
//   + 契约 docs/gzh-p1-contract-20260930.md §1/§7 新增规则(同分 priority)与公众号场景 3 条。
// 浮点断言: score 精确值比较统一用 1e-9 容差。
// 装载说明: 仓库根 package.json 有 "type":"module"(wechatbot-ai/auth 各凭自家无 type 的 package.json 保持 CJS,
//   gzh 目录没有) → 本 checkout 里 require('./kb_engine.js') 会被判成 ESM 报 ERR_REQUIRE_ESM。
//   部署环境(ECS)桥按 CJS 跑 server.js, kb_engine.js 本身就是标准 CJS。测试不改仓库第三份文件,
//   直接用 CommonJS 包装函数执行源文件 —— 语义与 Node 按 CJS 装载完全一致。
const assert = require("node:assert/strict");
const path = require("node:path");
const fs = require("node:fs");
const ENGINE_PATH = path.join(__dirname, "kb_engine.js");
function loadCjs(file) {
  const src = fs.readFileSync(file, "utf8");
  const mod = { exports: {} };
  // eslint-disable-next-line no-new-func
  const wrapped = new Function("module", "exports", "require", "__filename", "__dirname", src + "\n//# sourceURL=" + file);
  wrapped(mod, mod.exports, require, file, path.dirname(file));
  return mod.exports;
}
const { searchKb, KB_CONSTANTS } = loadCjs(ENGINE_PATH);

const EPS = 1e-9;
let cases = 0;
function T(name, fn) { fn(); cases++; console.log("PASS " + String(cases).padStart(2, "0") + " | " + name); }
function scoreEq(actual, expected, label) {
  assert.ok(Math.abs(actual - expected) < EPS, label + ": score=" + actual + " 期望=" + expected);
}

// ── 0. 常量逐一对齐 Rust L9-43 ─────────────────────────────────────────────────
T("KB_CONSTANTS 与 kb_matcher.rs L9-43 逐值对齐", () => {
  assert.equal(KB_CONSTANTS.KEYWORD_THRESHOLD, 0.6);     // L10 (score_entry 未引用, 随源导出)
  assert.equal(KB_CONSTANTS.FUZZY_THRESHOLD, 0.5);       // L13 (同上)
  assert.equal(KB_CONSTANTS.KEYWORD_BASE_SCORE, 0.9);    // L16
  assert.equal(KB_CONSTANTS.KEYWORD_SHORT_SCORE, 1.0);   // L27
  assert.equal(KB_CONSTANTS.EXACT_SCORE, 1.0);           // L30
  assert.equal(KB_CONSTANTS.FUZZY_BASE_SCORE, 0.5);      // L33
  assert.equal(KB_CONSTANTS.FUZZY_RATIO_WEIGHT, 0.3);    // L36
  assert.equal(KB_CONSTANTS.COVERAGE_MIN, 0.34);         // L39
  assert.equal(KB_CONSTANTS.COVERAGE_BASE_SCORE, 0.3);   // L41
  assert.equal(KB_CONSTANTS.COVERAGE_WEIGHT, 0.5);       // L43
  assert.deepEqual([...KB_CONSTANTS.GENERIC_QUESTION_KEYWORDS],  // L21-24 全 14 词逐字
    ["多少", "几个", "多大", "多久", "什么", "为什么", "为啥", "怎么", "怎么样", "怎么办", "哪个", "哪些", "几点"]);
});

// ── 1. 关键词层 (score_entry L189-212) ─────────────────────────────────────────
T("test_keyword_hit_priority (Rust L305-315): 循环首个包含词 多少钱 命中, 5字<=3*2 走短消息 1.0", () => {
  const entries = [{ q: "多少钱", a: "99元", keywords: "价格,多少钱", priority: 0 }];
  const r = searchKb(entries, "你好多少钱", 3);
  assert.equal(r.length, 1);
  assert.equal(r[0].q, "多少钱");
  assert.equal(r[0].a, "99元");
  assert.equal(r[0].reason, "short");                     // Rust KeywordHit∧短消息 (L199-203)
  scoreEq(r[0].score, 1.0, "短消息纯命中");                // assert_eq!(r.score, KEYWORD_SHORT_SCORE)
});

T("test_keyword_short_message (Rust L317-323): 消息本身就是关键词 价格 → 1.0", () => {
  const entries = [{ q: "多少钱", a: "99元", keywords: "价格", priority: 0 }];
  const r = searchKb(entries, "价格", 3);
  assert.equal(r.length, 1);
  assert.equal(r[0].reason, "short");
  scoreEq(r[0].score, 1.0, "短消息纯命中");
});

T("KEYWORD_BASE_SCORE 0.9 档 (L16/L202): 消息长度 > kw*2 → keyword 0.9", () => {
  const entries = [{ q: "价格问题", a: "68/168/488", keywords: "价格", priority: 0 }];
  const r = searchKb(entries, "年卡的价格是多少", 3); // 8 字 > 2*2=4
  assert.equal(r.length, 1);
  assert.equal(r[0].reason, "keyword");
  scoreEq(r[0].score, 0.9, "关键词命中基础分");
});

T("test_generic_question_keyword_not_strong_hit (Rust L325-333): 9/18 语音教训复刻, 纯疑问词 多少 整词拦截", () => {
  const entries = [{ q: "能便宜点吗", a: "价格做不了主哈", keywords: "多少", priority: 0 }];
  for (const msg of ["那今天最低温度是多少呢", "最低温度是多少呢"]) {
    const r = searchKb(entries, msg, 3);
    assert.equal(r.length, 0, msg + ": 纯疑问词关键词不应构成任何命中, 更不应 0.9 强命中");
    assert.equal(r.filter((x) => x.score >= 0.85).length, 0, "≥0.85 强命中必须为 0 (Rust find_best min_score 0.85 返 None 的等价)");
  }
});

T("黑名单 14 词全表整词拦截 (L21-24): 消息=词本身, 无关条目一律不命中", () => {
  const entries = [{ q: "无关条目问题", a: "x", keywords: "多少,几个,多大,多久,什么,为什么,为啥,怎么,怎么样,怎么办,哪个,哪些,几点", priority: 0 }];
  for (const w of KB_CONSTANTS.GENERIC_QUESTION_KEYWORDS) {
    const r = searchKb(entries, w, 3); // 消息恰好=黑名单词 → 关键词层 skip, 精确/模糊/覆盖度都不该把它捞起来
    assert.equal(r.length, 0, "纯疑问词 " + w + " 不应命中");
  }
});

T("test_topic_keyword_still_hits (Rust L335-341): 组合词 多少钱 不在黑名单, 照常强命中", () => {
  const entries = [{ q: "这个多少钱", a: "99元", keywords: "多少钱", priority: 0 }];
  const r = searchKb(entries, "这个多少钱", 3);
  assert.equal(r.length, 1);
  assert.equal(r[0].reason, "short");           // 5 字 <= 3*2 → 关键词层短路直返(先于精确层, L189<L214)
  scoreEq(r[0].score, 1.0, "组合疑问词照常命中");
});

// ── 2. 精确层 (score_entry L214-224) ───────────────────────────────────────────
T("test_exact_match (Rust L343-349) + ASCII 折叠与 | 多问法 (L215-216)", () => {
  assert.equal(searchKb([{ q: "你好", a: "您好!", keywords: "", priority: 0 }], "你好", 3)[0].reason, "exact");
  const r1 = searchKb([{ q: "你好", a: "您好!", keywords: "", priority: 0 }], "你好", 3);
  scoreEq(r1[0].score, 1.0, "EXACT_SCORE");
  const r2 = searchKb([{ q: "Hello", a: "hi", keywords: "", priority: 0 }], "hello", 3); // eq_ignore_ascii_case: 仅 ASCII 折大小写
  assert.equal(r2[0].reason, "exact");
  const r3 = searchKb([{ q: "转人工|人工客服", a: "好的", keywords: "", priority: 0 }], "人工客服", 3); // split('|') 备用问法
  assert.equal(r3[0].reason, "exact");
  const r4 = searchKb([{ q: "Ωmega测试", a: "x", keywords: "", priority: 0 }], "ωmega测试", 3);
  assert.equal(r4[0].reason, "fuzzy"); // 非 ASCII Ω/ω 精确层不折(L216), 落到模糊层全量 to_lowercase 命中(L231) → 判据顺序钉死
  scoreEq(r4[0].score, 0.5 + 0.3 * 1.0, "等长 ratio=1");
});

// ── 3. 模糊层 (score_entry L226-244) ───────────────────────────────────────────
T("test_fuzzy_match (Rust L351-360): 发货 ⊂ 你们的发货时间 → 0.5+0.3*(2/7)≈0.585714", () => {
  const entries = [{ q: "你们的发货时间", a: "3天内", keywords: "", priority: 0 }];
  const r = searchKb(entries, "发货", 3);
  assert.equal(r.length, 1);
  assert.equal(r[0].reason, "fuzzy");
  scoreEq(r[0].score, 0.5 + 0.3 * (2 / 7), "FUZZY_BASE_SCORE + FUZZY_RATIO_WEIGHT*min/max");
  assert.ok(r[0].score > 0.5 && r[0].score < 1.0, "Rust 原断言区间");
});

T("模糊 q<3 门槛 (L228): 2字问法不走模糊层, 3字问法恰好放行", () => {
  const r2 = searchKb([{ q: "多少", a: "x", keywords: "", priority: 0 }], "请问多少", 3);
  // 多/少 不在虚词表(L49) → 单元[请,问,多,少], hay"多少 " 命中 多/少 = 2/4=0.5 → 覆盖度层 0.3+0.5*0.5=0.55
  // 若模糊门漏放(q 会被当 ≥3 收), 这里会先返回 0.5+0.3*(2/4)=0.65 的 fuzzy —— reason/score 双钉死门槛
  assert.equal(r2.length, 1);
  assert.equal(r2[0].reason, "coverage");
  scoreEq(r2[0].score, 0.55, "cpLen(q)=2 被 L228 挡在模糊层外, 只落到覆盖度");
  const r3 = searchKb([{ q: "多少钱", a: "x", keywords: "", priority: 0 }], "请问多少钱", 3); // q 恰好 3字 → 包含 → 0.5+0.3*(3/5)=0.68
  assert.equal(r3.length, 1);
  assert.equal(r3[0].reason, "fuzzy");
  scoreEq(r3[0].score, 0.68, "3字问法模糊边界");
});

// ── 4. 覆盖度层 (coverage_units L48-70 + score_entry L246-264) ─────────────────
T("覆盖度边界钉死: 1/3<0.34 挡下 | 0.5→0.55 | 1.0→0.8顶 | 单元数<2 门 (L49/L252-259)", () => {
  const e1 = [{ q: "GLM-5.3-Flash 有哪些核心优势", a: "三大优势", keywords: "", priority: 0 }];
  assert.equal(searchKb(e1, "智谱5.3是什么", 3).length, 0); // 单元[智,谱,5.3]仅 5.3 命中 → 1/3≈0.3333 < COVERAGE_MIN(0.34)
  const r2 = searchKb(e1, "智谱核心", 3);                    // 单元[智,谱,核,心] 核/心 命中 → 0.5 → 0.3+0.5*0.5=0.55
  assert.equal(r2.length, 1);
  assert.equal(r2[0].reason, "coverage");
  scoreEq(r2[0].score, 0.55, "覆盖度 0.5");
  const r3 = searchKb([{ q: "我们的核心优势很突出", a: "x", keywords: "", priority: 0 }], "优势核", 3);
  assert.equal(r3[0].reason, "coverage");                    // 单元 优/势/核 全命中(无子串包含故没走模糊) → 1.0 → 0.3+0.5=0.8
  scoreEq(r3[0].score, 0.8, "覆盖度满分钉死值(L42 注释 0.3+0.5*1.0=0.8 顶)");
  assert.equal(searchKb(e1, "智", 3).length, 0);             // 单元数 1 < 2 → 覆盖度层不启用(L252)
});

// ── 5. 检索入口 (search L133-144) ──────────────────────────────────────────────
T("test_empty_message (Rust L362-367): 空/纯空白消息返 []", () => {
  const entries = [{ q: "test", a: "ans", keywords: "kw", priority: 0 }];
  assert.equal(searchKb(entries, "", 5).length, 0);
  assert.equal(searchKb(entries, "   \t  ", 5).length, 0);   // trim 后为空 (L134)
  assert.equal(searchKb(entries, "　", 5).length, 0);        // 全角空格(White_Space)同裁
});

T("test_min_score_filter 判据等价 (Rust L369-375): test/hi 四层全不沾 → 无结果", () => {
  const entries = [{ q: "test", a: "ans", keywords: "", priority: 0 }];
  assert.equal(searchKb(entries, "hi", 3).length, 0); // 没关键词/不相等/q 与 msg 互不包含/"hi"单单元 → None
});

T("test_top_k_limit (Rust L377-385): 你好hello 双命中, topK=1 截到最高分 hello", () => {
  const entries = [
    { q: "你好", a: "答1", keywords: "你好", priority: 0 },   // 7字 > 2*2 → 0.9 keyword
    { q: "hello", a: "答2", keywords: "hello", priority: 0 }, // 7字 <= 5*2 → 1.0 short
  ];
  const r1 = searchKb(entries, "你好hello", 1);
  assert.equal(r1.length, 1);
  assert.equal(r1[0].q, "hello");
  scoreEq(r1[0].score, 1.0, "截断后保留最高分");
  const r2 = searchKb(entries, "你好hello", 2);
  assert.deepEqual(r2.map((x) => x.q), ["hello", "你好"]); // 分降序
  assert.equal(searchKb(entries, "你好hello", 0).length, 0); // truncate(0) 等价
  const four = ["价目表", "折扣表", "套餐表", "续费表"].map((q) => ({ q, a: "答", keywords: "报价", priority: 0 }));
  const d = searchKb(four, "发一份报价"); // topK 缺省 = 3 (契约§7)
  assert.equal(d.length, 3);
  assert.deepEqual(d.map((x) => x.q), ["价目表", "折扣表", "套餐表"]); // 同分(0.9)同 priority → 原顺序稳定
});

T("同分排序 priority 次键 (契约§7, Rust 无此字段——缺省 0 时即 Rust 原行为): priority 高者先, 同 priority 原序", () => {
  const base = [
    { q: "表A", a: "1", keywords: "报价", priority: 1 },
    { q: "卡B", a: "2", keywords: "报价", priority: 9 },
    { q: "同序C", a: "3", keywords: "报价", priority: 1 },
  ];
  const r = searchKb(base, "发一份报价", 5);
  assert.deepEqual(r.map((x) => x.q), ["卡B", "表A", "同序C"]); // 全 0.9 → priority 9 抢先, 两个 1 保持原序
  const flat = base.map((e) => ({ ...e, priority: 1 }));
  assert.deepEqual(searchKb(flat, "发一份报价", 5).map((x) => x.q), ["表A", "卡B", "同序C"]); // priority 相同 → 纯原序
});

// ── 6. 公众号场景 (契约§1 Keywords 字符串/数组双形态) ───────────────────────────
T("公众号G1「年卡多少钱」命中价格卡 (keywords 数组形态)", () => {
  const entries = [
    { q: "微客AI年卡多少钱", a: "年卡488元起，按规模分档低至5折", keywords: ["年卡", "价格"], priority: 0 },
    { q: "怎么下载", a: "官网 dingdang.asia", keywords: ["下载"], priority: 0 },
  ];
  const r = searchKb(entries, "年卡多少钱", 3);
  assert.equal(r.length, 1);
  assert.equal(r[0].q, "微客AI年卡多少钱");
  assert.equal(r[0].reason, "keyword"); // 5字 > 2*2=4 → 0.9 档 (L199)
  scoreEq(r[0].score, 0.9, "年卡关键词 0.9");
});

T("公众号G2「你们支持拼多多吗」命中平台 FAQ (keywords 字符串逗号形态)", () => {
  const entries = [
    { q: "叮咚小宝支持哪些平台", a: "千牛/淘宝天猫、拼多多、京东、闲鱼、快手、微信小店、抖音等", keywords: "拼多多,京东,淘宝,平台", priority: 0 },
  ];
  const r = searchKb(entries, "你们支持拼多多吗", 3); // 9字 > 3*2=6 → 0.9 keyword, 词序上 拼多多 先命中
  assert.equal(r.length, 1);
  assert.equal(r[0].q, "叮咚小宝支持哪些平台");
  assert.equal(r[0].reason, "keyword");
  scoreEq(r[0].score, 0.9, "平台词 0.9");
});

T("公众号G3「转人工」不因关键词表缺词产生 ≥0.9 强命中 (转人工靠桥 HUMAN_KEYS 前置, KB 不该抢答)", () => {
  const entries = [
    { q: "微客AI年卡多少钱", a: "488起", keywords: "年卡,价格", priority: 0 },
    { q: "支持哪些平台", a: "淘宝拼多多京东", keywords: "拼多多,平台", priority: 0 },
  ];
  const r = searchKb(entries, "转人工", 3);
  assert.equal(r.filter((x) => x.score >= 0.9).length, 0, "转人工不得出现 ≥0.9 强命中");
  assert.equal(r.length, 0, "四层判据均不该捞起转人工 (覆盖度 转/人/工 无命中)");
});

console.log("ALL GREEN — kb_engine.test.cjs " + cases + " 组判据用例全部通过 (真值: src-tauri/src/kb_matcher.rs L9-386)");
