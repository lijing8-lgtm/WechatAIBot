// brain.js — 微客AI 决策大脑上云 (老板 2026/9/20 拍板 "1,2,3都上云。执行。")
//
// 三个新增接口 (挂 authMiddleware, 老客户端零调用零影响; 回滚 = server.js 摘掉挂载行 + restart):
//   GET  /api/brain/config  拟人参数/策略下发 (客户端有等值兜底默认, 断网行为不变)
//   GET  /api/brain/corpus  出厂语料(行业包/base_common)+内置人设预设下发 (?v= 版本比对, 未变只回版本)
//                           —— 5.9.19 起安装包不再携带这些语料 (见 tools/build_installer.ps1 新闸)
//   POST /api/brain/decide  云端决策: 客户端上报"看到什么"(原文+本地数据渲染块+素材清单+上下文),
//                           服务端组装完整提示词(模板在本文件, 客户端不再持有) → 调 LLM →
//                           回"怎么回"(文本+素材引用+用量)。素材标记在服务端先验清单, 客户端
//                           is_sendable_ref 末闸保持最终权威不动。
//
// 与 /api/ai/chat 同口径: authMiddleware + rateLimit + getUserPlanActive + license 402 硬停 +
// quota.consume/refund + callUpstreamAI (qwen 池 → deepseek 备胎)。余额语义/退款语义零偏差。
//
// 模板移植底稿: 客户端 ai.rs (inject_style_rules / style_variant / identity_block /
// 记事规则 / 说话的分寸 / 素材发送规则) —— 2026-09-20 版逐字节对齐, 改这里必须同步改 ai.rs
// (或反之), 两边不一致 = 云端决策与本地降级行为漂移。

"use strict";
const express = require("express");
const fs = require("fs");
const path = require("path");

const BRAIN_DIR = process.env.BRAIN_DIR || path.join(__dirname, "..", "brain");
const DECIDE_MAX_CHARS = parseInt(process.env.BRAIN_DECIDE_MAX_CHARS || "30000", 10);
const DECIDE_MAX_HISTORY = 20;              // 客户端 CONTEXT 10 轮 = 20 条, 这里同上限
const DECIDE_MAX_MEDIA = 50;
const DECIDE_MAX_IMAGES = 6;                // 与叮当 ai/reply 的 images[:6] 同档
const BLOCK_MAX_CHARS = 8000;               // 单个渲染块上限 (kb/rag/express 等)

// ---------- 磁盘数据 (brain/config.json / brain/corpus.json, mtime 缓存) ----------
let _cfg = null, _cfgMtime = 0;
let _corpus = null, _corpusMtime = 0;

function readJsonCached(file, cur, curMtime) {
  const p = path.join(BRAIN_DIR, file);
  let st;
  try { st = fs.statSync(p); } catch (_) { return [cur, curMtime]; }
  if (st.mtimeMs === curMtime && cur) return [cur, curMtime];
  try {
    const parsed = JSON.parse(fs.readFileSync(p, "utf8"));
    return [parsed, st.mtimeMs];
  } catch (e) {
    console.error(`[BRAIN] ${file} 解析失败: ${e.message}` + (cur ? " (沿用内存旧版)" : " (无旧版, 接口将回 500)"));
    return [cur, curMtime];
  }
}
function loadConfig() {
  [_cfg, _cfgMtime] = readJsonCached("config.json", _cfg, _cfgMtime);
  return _cfg;
}
function loadCorpus() {
  [_corpus, _corpusMtime] = readJsonCached("corpus.json", _corpus, _corpusMtime);
  return _corpus;
}

// ---------- 提示词模板 (与客户端 ai.rs 逐字节对齐, 勿改字) ----------
const PERSONA_FALLBACK = "你是店里的接待, 帮老板看微信, 短句口语, 不发 emoji。";

const NOTE_RULE =
  "\n\n## 记事规则 (仅状态变化时用)\n对方这条消息让某件事的状态变了 (提出新需求/推进/办结/取消/明确说不需要) 时, 在回复最后一行单独输出一行, 格式:\n⟦记⟧事项|状态|对方原话\n状态只能写: 进行中/已办结/已拒绝\n例: 对方说\"我自己装好了，不需要了\" → 正常回复完, 最后一行写 ⟦记⟧换灯泡|已办结|我自己装好了，不需要了\n其余任何情况都绝对不要输出⟦记⟧那行, 正常回复就好。\n";

const BREVITY_RULE =
  "\n\n## 说话的分寸\n一次回复就 1~2 句话, 说完就停。只有对方明确要求详细介绍时才多说几句。绝不要一口气输出一大段文字, 没人爱看长篇大论。\n";

const STYLE_RULES =
  "\n\n[回复风格] 像真人微信打字:\n" +
  "- 不用句号、书名号、分号、破折号、省略号\n" +
  "- 不列举不分点, 一句内逗号不超 2 个, 疑问句一个 ?\n" +
  "- 语气词是调味料不是主食: 三条回复里最多一条以 哈/呢/呀/嘛 收尾;\n" +
  "不要重复你上一条消息用的收尾方式; 多数回复直接以内容结尾, 不加语气词\n" +
  "- 好=价格表发您啦 看下哈  差=您好, 价格表已发您, 请查收。\n" +
  "- 对方连发多条时合并理解只回一条, 绝不说刚说过的话 (李女士 3 条同款回复实证, 老板 9/10)\n";

const CALLEE_RULES =
  "\n[称谓硬约束] 客户称谓统一用「咱」「咱们」或直接无称谓, 严禁用:\n" +
  "- 「亲」 / 「亲爱的」 / 「家人们」 (客服腔)\n" +
  "- 「您」 / 「您好」 / 「请问您」 (敬称过度)\n" +
  "- 「老板」/「老板在吗」自指\n" +
  "例: 好=咱看下哈 / 收到啦  差=亲,您看下哈 / 您好,这边帮您看。\n";

const LANG_RULES =
  "[语言跟随] 对方用什么语言发消息, 你就用同一语言回复(简中/繁中/英/日/韩/俄等);\n" +
  "- 对方中英夹杂就跟着重夹杂; 专有名词/价格/型号保持原文不翻译\n" +
  "- 你的外语要像该语言母语的日常口语, 不要书面腔; 上面的打字风格规则同样适用于外语回复\n";

// 与客户端 ai.rs style_variant 同一组微风格 (chat_id FNV-1a 64 取模, 同一联系人恒定)
const STYLE_VARIANTS = [
  "你平时打字干脆, 句子短, 基本不带语气词",
  "你偶尔用\"哈哈\"开头回应对方的玩笑, 其他时候不带语气词",
  "你喜欢用\"行\"\"成\"\"得嘞\"这类短应答词开头",
  "你习惯把长话拆短, 一条消息只说一件事, 必要时用空格断句",
];
function styleVariant(chatId) {
  // FNV-1a 64: offset 0xcbf29ce484222325, prime 0x100000001b3 (BigInt 复刻 Rust u64 wrapping)
  let h = 0xcbf29ce484222325n;
  const prime = 0x100000001b3n;
  const mask = (1n << 64n) - 1n;
  const bytes = Buffer.from(String(chatId || ""), "utf8");
  for (const b of bytes) {
    h ^= BigInt(b);
    h = (h * prime) & mask;
  }
  return STYLE_VARIANTS[Number(h % 4n)];
}

// 客户端 ai.rs identity_block 逐字节移植 (空 4 字段 → 空串)
function identityBlock(idn) {
  const nickname = String((idn || {}).nickname || "").trim();
  const gender = String((idn || {}).gender || "").trim();
  const birthday = String((idn || {}).birthday || "").trim();
  const hometown = String((idn || {}).hometown || "").trim();
  if (!nickname && !gender && !birthday && !hometown) return "";
  const facts = [];
  if (nickname) facts.push(`姓名/称呼：${nickname}`);
  if (gender) facts.push(`性别：${gender}`);
  if (birthday) facts.push(`生日：${birthday}`);
  if (hometown) facts.push(`籍贯：${hometown}`);
  const unfilled = [];
  if (!nickname) unfilled.push("姓名");
  if (!gender) unfilled.push("性别");
  if (!birthday) unfilled.push("生日");
  if (!hometown) unfilled.push("籍贯");
  let s = "\n\n## 你的真实身份（用户设定的个人信息，聊天中涉及你个人的问题一律以此为准）\n";
  s += facts.join("\n");
  s += "\n- 对方问你是不是机器人：你是老板本人/店里的接待，在微信上亲自回消息，不提 AI。\n";
  s += "- 涉及上面信息的问题按此答，一字不差；没设定";
  if (unfilled.length) s += `（${unfilled.join("、")}）`;
  s += "的内容，一律说“这个我回头给您确认下”，严禁编造，也别说“没填/不想说”。\n";
  s += "- 对方没问你的个人信息，不主动交代。\n";
  return s;
}

// 客户端 ai.rs:539-557 素材清单+发送规则逐字节移植 (决策核心, 只在服务端存在)
function mediaRulesBlock(media) {
  if (!media.length) return "";
  let hint = "\n\n[可发送资料库, 客户索要资料时按需发送, 只允许发送下面列出的文件]:\n";
  for (const m of media) {
    const tag = m.kind === "image" ? "SEND_IMAGE" : "SEND_FILE";
    hint += `- ${m.filename}: ${m.desc} → [${tag}:${m.path}]\n`;
  }
  hint +=
    "[发送规则]: 先判断客户这条消息有没有**明确开口索要资料** (说出资料名/文件名, 或说\"发我一份\"\"发个XX\"\"把XX发来\")。只是问价格、问产品、问功能、闲聊, 都不算索要 → 只用文字回复, 绝不追加任何标记。\n" +
    "只有客户明确开口索要, 且上面清单里有对应文件 → 在回复最末尾原样追加对应方括号标记, 一行一个, 不要写在正文里。\n" +
    "标记必须单独占一行 (先换行再写标记), 绝对不能和正文挤在同一行。\n" +
    "判断有没有只看上面的文件名: 客户索要的资料名与任一文件名相同或明显指同一份 (如\"产品报价单\"=产品报价单.txt) → 必须发, 不要被别的知识库内容带偏、也不要反问。\n" +
    "上面没有的资料一律不发, 回复: 目前没有这份资料, 我让老板补上。不追加标记。绝不编造路径。\n" +
    "学习类资料(不在上表)任何时候都不发送。\n" +
    "客户没有明确开口要时绝不主动发送任何资料/图片 — 哪怕话术上下文提到了资料名 (比如自己在推销里说\"您发报价单是想看哪款\"), 那不是客户在要, 发了就是骚扰。只有客户本人明确开口要, 才追加标记。";
  return hint;
}

// ---------- 提示词组装 (顺序 = 客户端 build_prompt_v2 + ai_call_media 注入序) ----------
function buildSystem(b, media) {
  let sys;
  let haveIdentity = true;
  if (b.persona && typeof b.persona.builtin === "string" && b.persona.builtin) {
    // 出厂人设: 语料库里按 id 解析 (模板不出客户端)
    const c = loadCorpus() || {};
    const presets = (c.persona && c.persona.presets) || [];
    const p = presets.find((x) => x && x.id === b.persona.builtin);
    sys = p && p.system_prompt ? p.system_prompt : PERSONA_FALLBACK;
  } else if (typeof b.persona_text === "string" && b.persona_text.trim()) {
    // 商家自定义人设 (客户端已拼好, 含身份块则 identity 字段为空 → identityBlock 返回 "")
    sys = b.persona_text;
    haveIdentity = false;
  } else {
    sys = PERSONA_FALLBACK;
  }
  if (haveIdentity) sys += identityBlock(b.identity);

  // 客户长期画像 (客户端已做 strip_closed_topics 净化, 这里只套模板)
  const pai = typeof b.profile_ai === "string" ? b.profile_ai.trim() : "";
  const puser = typeof b.profile_user === "string" ? b.profile_user.trim() : "";
  if (pai || puser) {
    let blk = "\n\n## 客户长期画像\n";
    if (pai) blk += `AI 总结: ${pai}\n`;
    if (puser) blk += `人工补充: ${puser}\n`;
    sys += blk;
  }
  // 客户手头的事 (只列进行中条目, 客户端已过滤)
  if (Array.isArray(b.ledger_topics) && b.ledger_topics.length) {
    sys += "\n\n## 客户手头的事 (心里有数就行, 对方没接话就不要反复追)\n";
    for (const t of b.ledger_topics.slice(0, 20)) {
      if (typeof t === "string" && t.trim()) sys += `- ${t.trim()}\n`;
    }
  }
  // 表情教学块 (客户端按会话哈希闸渲染, 原文拼接)
  if (typeof b.emoji_block === "string" && b.emoji_block) sys += b.emoji_block;
  // 恒定规则
  sys += NOTE_RULE;
  sys += BREVITY_RULE;
  // 风格注入 (inject_style_rules 全套, 顺序一致)
  sys += STYLE_RULES;
  sys += CALLEE_RULES;
  sys += `[你的打字习惯] ${styleVariant(b.chat_id)}\n`;
  sys += LANG_RULES;
  // 素材库 (最后, 与 ai_call_media 注入位置一致)
  sys += mediaRulesBlock(media);
  return sys;
}

function buildUser(b) {
  // 客户端渲染好的核心动态段 (消息+KB+近况+RAG+时间+天气) 原样作底,
  // pipeline 级 hint (模糊消息/语音口语/快递轨迹) 客户端拼进 user_extra_tail。
  let user = typeof b.user_prompt_core === "string" && b.user_prompt_core
    ? b.user_prompt_core
    : `${b.user_text}\n`;
  if (typeof b.user_extra_tail === "string" && b.user_extra_tail) user += b.user_extra_tail;
  return user;
}

// 素材标记提取 + 清单校验 (客户端 extract_media_refs 对应实现; 幻觉路径一律剥除)
// 校验通过的标记**按客户端 watcher 惯例拼回文本尾部** (单独占一行) —
// 发送链路保持与本地组装完全一致: watcher 对最终文本 extract_media_refs → is_sendable_ref 末闸。
function extractAndValidateMedia(raw, media) {
  const allow = new Set();
  for (const m of media) { allow.add(m.path); allow.add(m.filename); }
  const refs = [];
  const kindOf = new Map();
  const stripped = String(raw || "").replace(/\[(SEND_FILE|SEND_IMAGE):([^\]\n]+)\]/g, (_all, kind, path) => {
    const p = path.trim();
    if (allow.has(p)) {
      if (!refs.includes(p)) {
        refs.push(p);
        kindOf.set(p, kind);
      }
      return ""; // 从正文剥离
    }
    return ""; // 不在清单 = 幻觉, 静默剥除 (降级为纯文本回复, 绝不外发)
  });
  let text = stripped.trim();
  for (const p of refs) {
    text += `\n[${kindOf.get(p)}:${p}]`;
  }
  return { text, media_refs: refs };
}

// ---------- 路由 (deps 注入: 复用 server.js 的闸与上游, 不绕任何一道) ----------
function makeBrainRouter(deps) {
  const {
    authMiddleware, rateLimit, callUpstreamAI, getUserPlanActive,
    licenseBlocked, licenseGate, quota, UPSTREAM_MODEL, DEFAULT_MAX_TOKENS,
  } = deps;
  const r = express.Router();

  // 1) 参数/策略下发 (JWT 即可, 内容为运行参数非语料)
  r.get("/api/brain/config", authMiddleware, (req, res) => {
    const cfg = loadConfig();
    if (!cfg) return res.status(500).json({ success: false, error: "brain_config_missing" });
    res.json({ success: true, ...cfg });
  });

  // 2) 出厂语料下发 (与 /api/embed 同订阅闸: 只拦确定 inactive, 402)
  r.get("/api/brain/corpus", authMiddleware, async (req, res) => {
    try {
      const uid = req.user.user_id;
      const tok = (req.headers.authorization || "").replace(/^Bearer\s+/i, "");
      const pa = await getUserPlanActive(uid, tok);
      if (licenseGate.shouldHardBlock(pa)) {
        const rr = licenseGate.hardBlockReason(pa);
        return res.status(402).json({ success: false, error: "license_expired", license_expired: true, reason: rr.reason, message: rr.message });
      }
      const c = loadCorpus();
      if (!c) return res.status(500).json({ success: false, error: "brain_corpus_missing" });
      const wantV = parseInt(req.query.v, 10);
      if (Number.isFinite(wantV) && wantV === c.version) {
        return res.json({ success: true, version: c.version, unchanged: true });
      }
      console.log(`[BRAIN] corpus uid=${uid} v=${c.version} packs=${Object.keys(c.packs || {}).length} persona=${(c.persona && c.persona.presets || []).length}`);
      res.json({ success: true, version: c.version, persona: c.persona, packs: c.packs });
    } catch (e) {
      console.error("[BRAIN] corpus ERROR:", e.message);
      res.status(500).json({ success: false, error: "corpus_failed" });
    }
  });

  // 3) 云端决策 (与 /api/ai/chat 同口径: 校验 → license 402 → quota → 上游 → 失败退款)
  r.post("/api/brain/decide", authMiddleware, rateLimit, async (req, res) => {
    try {
      const b = req.body || {};
      const userText = typeof b.user_text === "string" ? b.user_text : "";
      const images = Array.isArray(b.images) ? b.images.filter((x) => typeof x === "string" && x).slice(0, DECIDE_MAX_IMAGES) : [];
      if (!userText.trim() && images.length === 0) {
        return res.status(400).json({ success: false, error: "user_text 必填" });
      }
      // 尺寸闸 (先校验后扣费, 同 chat 的教训)
      const history = Array.isArray(b.history)
        ? b.history.filter((m) => m && typeof m.content === "string" && (m.role === "user" || m.role === "assistant")).slice(-DECIDE_MAX_HISTORY)
        : [];
      let totalChars = userText.length + history.reduce((n, m) => n + m.content.length, 0);
      const capBlock = (v) => (typeof v === "string" && v ? (totalChars += Math.min(v.length, BLOCK_MAX_CHARS), v.slice(0, BLOCK_MAX_CHARS)) : null);
      const userPromptCore = capBlock(b.user_prompt_core);
      const userExtraTail = capBlock(b.user_extra_tail);
      const emojiBlock = capBlock(b.emoji_block);
      const profileAi = capBlock(b.profile_ai);
      const profileUser = capBlock(b.profile_user);
      if (totalChars > DECIDE_MAX_CHARS) {
        return res.status(400).json({ success: false, error: `请求文本过长 (最多 ${DECIDE_MAX_CHARS} 字)` });
      }
      const media = Array.isArray(b.media)
        ? b.media
            .filter((m) => m && typeof m.path === "string" && m.path && typeof m.filename === "string")
            .slice(0, DECIDE_MAX_MEDIA)
            .map((m) => ({ filename: String(m.filename), desc: String(m.desc || ""), path: String(m.path), kind: m.kind === "image" ? "image" : "file" }))
        : [];
      const ledgerTopics = Array.isArray(b.ledger_topics) ? b.ledger_topics : [];

      const userId = req.user.user_id;
      const token = (req.headers.authorization || "").replace(/^Bearer\s+/i, "");
      const planActive = await getUserPlanActive(userId, token);
      if (licenseBlocked(res, planActive)) {
        console.warn(`[LICENSE] uid=${userId} 硬停 brain.decide (reason=${planActive.reason || "inactive"})`);
        return;
      }
      const qr = quota.consume(userId, planActive.plan, planActive.active, planActive.activatedAt);
      if (!qr.ok) {
        console.warn(`[QUOTA] uid=${userId} REJECT ${qr.reason} (brain.decide)`);
        return res.status(429).json({
          success: false,
          error: qr.reason,
          message: qr.reason === "quota_daily" ? "今日回复已达上限, 请明天再试" : "本周额度已用完, 下周自动释放; 升级套餐可立即获得更多额度",
          quota_info: qr.quota_info,
        });
      }

      try {
        const sys = buildSystem(
          { ...b, profile_ai: profileAi, profile_user: profileUser, emoji_block: emojiBlock, ledger_topics: ledgerTopics },
          media
        );
        const user = buildUser({ ...b, user_prompt_core: userPromptCore, user_extra_tail: userExtraTail });
        const messages = [{ role: "system", content: sys }];
        for (const m of history) messages.push({ role: m.role, content: m.content });
        if (images.length) {
          const content = [{ type: "text", text: user }];
          for (const b64 of images) {
            // 与客户端 context.rs 同格式; 允许裸 b64 或带 data: 前缀
            const url = b64.startsWith("data:") ? b64 : `data:image/png;base64,${b64}`;
            content.push({ type: "image_url", image_url: { url } });
          }
          messages.push({ role: "user", content });
        } else {
          messages.push({ role: "user", content: user });
        }

        const upstream = await callUpstreamAI(messages, {
          model: UPSTREAM_MODEL,
          max_tokens: DEFAULT_MAX_TOKENS,
          temperature: 0.7,
        });
        const raw =
          (upstream && upstream.choices && upstream.choices[0] && upstream.choices[0].message && upstream.choices[0].message.content && upstream.choices[0].message.content.toString()) || "";
        if (!raw.trim()) {
          // 空回复: 退款, 让客户端走本地降级链 (与 chat 空内容同危害)
          try { quota.refund(userId); } catch (_) {}
          return res.status(502).json({ success: false, error: "empty_content", message: "AI 服务暂时不可用, 本次未消耗额度, 请稍后重试" });
        }
        const { text, media_refs } = extractAndValidateMedia(raw, media);
        console.log(`[BRAIN] uid=${userId} OK chars=${raw.length} media=${media_refs.length}/${media.length} hist=${history.length}`);
        res.json({ success: true, text, media_refs, usage: (upstream && upstream.usage) || null, model: UPSTREAM_MODEL });
      } catch (e) {
        console.error(`[BRAIN] ERROR: ${e.message}`);
        try { quota.refund(userId); } catch (_) {}
        if (e.message.includes("all_keys_failed") || e.message.includes("cooling down") || e.message.includes("upstream_timeout")) {
          return res.status(503).json({ success: false, error: e.message, message: "AI 服务暂时不可用, 本次未消耗额度, 请稍后重试" });
        }
        return res.status(502).json({ success: false, error: "upstream_error", message: "AI 服务暂时不可用, 本次未消耗额度, 请稍后重试", detail: String(e.message).slice(0, 120) });
      }
    } catch (e) {
      console.error("[BRAIN] FATAL:", e.message);
      res.status(500).json({ success: false, error: "brain_failed" });
    }
  });

  return r;
}

module.exports = { makeBrainRouter, loadConfig, loadCorpus };
