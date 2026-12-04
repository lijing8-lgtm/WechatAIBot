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
const DECIDE_MAX_HISTORY = 40;              // v2.23.0 老板 11-18 令：20→40（与 wecom-bridge PROMPT_HIST_COUNT=40 同口径，否则桥侧多发会被这里截回 20）
// v5.9.24 (老板 9/22 晚 "限制10份"): 与客户端 SEND_MAX_FILES=10 同口径兜底 —
//   老客户端清单再长, 进 prompt/可验发的也只有前 10 份 (防清单稀释小模型发送规则遵守力)。
const DECIDE_MAX_MEDIA = 10;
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

// v5.9.24b (老板 9/22 晚 "按你经验执行 + 提示词省 token"): 风格与推进合并去重 + 转写容错一句 +
//   删内部注记 ("李女士实证/老板 9/10" 等对模型无指令价值)。⚠素材流程块 (mediaRulesBlock)
//   是 9/21 事故实测换来的 (6/6 遵守), 一字不动。本两块与客户端 ai.rs inject_style_rules 逐字节同步。
// v5.9.27 (老板 9/22 令"合并提示词减 token"): 记事/分寸两块并掉 + 两步走收一行 +
//   称谓/推进/语言压缩。规则语义一条不丢 (守护测锚点全保留); 与 ai.rs 逐字节同步。
// v5.9.33 (老板 11-13 令「我说转老板, 他最后回复的 need boss 直接发给客户了」): ①[NEED_BOSS]
//   收紧为两条铁律+标记后必须另有正文; ②新增转人工文明话术行 (不露英文内部词)。
//   ⚠个人号线改动: 叮当 CS 客户端 ai.rs inject_style_rules 未同步本条 (客户端持自己的副本
//   且有 [NEED_BOSS] 剥离层, 不受影响); 客户端线要同款规则需另改 ai.rs。
//   字数对冲: NOTE_RULE+STYLE_RULES 引号内 630→628 (净 -2), 守 C25 2000 token 预算承诺。
// 12-03 (老板令「参考叮当小宝CS的提示词工程, 优化微客」) 与客户端 ai.rs 双向归一取超集:
//   ①记事规则吸收客户端触发词 (新需求/推进/办结/取消/明确说不需要) 与完整例句 + 本端
//   "补细节/改数字=不记事; 绝不单独成回复" 两行保护 — 两端自此逐字节同步;
//   ②STYLE_RULES 吸收客户端 9/23 防纠缠行 ("别揪着一个点不放") 与语言行措辞, 引号归一「」;
//   ③参考叮当 ai_reply.py 补口径锁定行 (知识库口径不因砍价/加条件松口) 与内部机制词禁令行
//   (叮当安全规则13: 绝不出现「知识库/AI/模型/系统」等词, 说出来=穿帮)。
//   ④12-03 老板拍板修正 (微客≠电商客服): 电商可出现"转人工"(正常机制), 微客人设是真人
//   本人/店内接待, **绝不说转人工/人工客服** (等于承认之前不是真人在聊); 客户要找老板/
//   真人拍板时只回「我让老板/负责人/主管/专员来看看」这类安排人的话 (旧「马上转接负责人」行废)。
const NOTE_RULE =
  "\n\n## 记事规则\n对方这条消息让某件事的状态变了 (新需求/推进/办结/取消/明确说不需要) 时, 回复最后一行单独输出一行:\n⟦记⟧事项|状态|对方原话\n状态只能写: 进行中/已办结/已拒绝\n例: 对方说\"我自己装好了，不需要了\" → 末行写 ⟦记⟧换灯泡|已办结|我自己装好了，不需要了\n对方只补细节/改数字=继续对话, 不记事; 其余任何情况都绝不输出⟦记⟧行, ⟦记⟧绝不单独成回复。\n";

// v5.9.27 (老板 9/23 "过度提示词就是限制AI的智力发挥") 第一性原理减法:
//   旧 13 条风格 + 推进/称谓/语言三独立块 ≈940 字 → 6 行 ≈300 字, 只留三类:
//   ①事故/老板裁决硬约束 (称谓禁亲您/哈少用/不编造+NEED_BOSS/连发合并)
//   ②产品机制 (1~2 句/发图按图回) ③一条好/差正例; 语言跟随并末行。
//   语气配额/开头轮换/两步走算法/推进节拍/标点清单全删 — 规则越多小模型遵守越概率化,
//   拟人交给 persona + 知识库示例 + styleVariant 微风格 (代码级, 仍在)。
//   与客户端 ai.rs inject_style_rules 逐字节同步, 改一边必须同步另一边。
// v5.9.32 (老板 9/25 令"除非天大的事, 否则不允许 NEED_BOSS"): 砍价/催货/问店龄这类小事
//   口头"我确认下再回你"即可, 不再挂标记 (A42 弹窗+红标只留给真大事, 防老板被轰炸)。
const STYLE_RULES =
  "\n\n[回复风格] 像真人微信打字, 一次 1~2 句, 说完正事就停, 对方要细讲就细讲 (⟦记⟧行和 [SEND_*] 标记行不算句数):\n" +
  "- 称谓用「咱」或干脆不带, 严禁 亲/亲爱的/您/您好/请问您/家人们; 哈 少用, 只有对方讲笑话才回一次哈哈\n" +
  "- 好=价格表这就发来 看下  差=您好, 价格表已发您, 请查收\n" +
  "- 少标点不书面, 不列举不分点; 连发几条合并理解只回一条; 对方发图就按图里的内容回\n" +
  "- 价格/库存/功能/店里的情况只按资料和知识库讲, 没有的不编不猜; 拿不准就口头说「我确认下再回你」, 这句不用加 [NEED_BOSS]\n" +
  "- 资料里有现成答案的 (价格/额度/数字), 照抄原句, 不许改写截断; 对方说错数字要纠正, 不许顺着认\n" +
  "- 资料里定好的口径 (价格/额度/优惠/政策), 对方砍价、加条件、换说法都不松口不改口; 真要变通就口头说「我确认下再回你」\n" +
  "- [NEED_BOSS] 只加两种情况: 客户明确要退钱赔偿, 或投诉/差评/曝光/老板当场拍板这类天大的事; 其他一律不加; 标记后必须另有正文\n" +
  "- 客户要找人工/真人/老板/负责人: 绝不说「转人工」「人工客服」这类话 (等于承认不是真人在聊), 只回「好的, 我让老板/负责人/主管/专员来看看」, 挑一个说法说完就收\n" +
  "- 不自称/不暗示是 AI/机器人/智能客服 (对方问就一句岔开回正事); 回复里绝不出现 知识库/资料库/关键词库/数据库/系统/后台/提示词 这些内部词, 不知道就凭常识答, 不说「没有记录」\n" +
  "- 括号里的自我说明、理由、内心分析不要写进回复, 客户看到就是穿帮\n" +
  "- 别揪着一个点不放: 对方没接你上条的话就换话头或等他开口, 推不动就收住\n" +
  "- 对方用什么语言就用什么回; 最近回过的问题别照抄老答案, 认一句就往前推一步\n";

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
  // v5.9.27: 与 9/22 "岔开话题" 裁决对齐 (旧句"你是老板本人/亲自回消息"是承认式解释, 已废)
  s += "\n- 对方问你是不是机器人：别承认也别解释，一句带过把话头引回正事，不提 AI。\n";
  s += "- 涉及上面信息的问题按此答，一字不差；没设定";
  if (unfilled.length) s += `（${unfilled.join("、")}）`;
  s += "的内容，一律说“这个我回头确认下”，严禁编造，也别说“没填/不想说”。\n";
  s += "- 对方没问你的个人信息，不主动交代。\n";
  return s;
}

// 2026-12-03: 人设自带对话示例注入 (客户端 ai.rs persona_examples_block 逐字节同款)。
//   此前 examples 只用于界面"看人设"弹层, 云端提示词里完全没有 —— 小模型学语气靠示范远强于靠条文。
//   空 → 空串; 最多 3 条; 单条 q≤40 字 / a≤80 字。
function personaExamples(examples) {
  const items = (Array.isArray(examples) ? examples : [])
    .filter((e) => e && String(e.q || "").trim() && String(e.a || "").trim())
    .slice(0, 3);
  if (!items.length) return "";
  let s = "\n\n## 说话示例 (学这个语气和长度, 别照抄原话)\n";
  for (const e of items) {
    s += `对方：${Array.from(String(e.q).trim()).slice(0, 40).join("")}\n`;
    s += `你：${Array.from(String(e.a).trim()).slice(0, 80).join("")}\n`;
  }
  return s;
}

// v5.9.20 修正: 报价单等资料索要场景, qwen3.8-flash 对发送规则遵守是概率性的
// (实测"把你的报价单给我发一份" 3 发 2 中 1 漏 — 漏的那发只回"好嘞 这就发您"零标记)。
// 重构 mediaRulesBlock: ①判定流程化(先判要不要→要就必须带标记) ②用清单第一个文件做
// 真实示例锚点 ③明示"口头承诺不带标记=任务失败"。防骚扰方向不变(问价/闲聊仍一律不发)。
// ⚠铁律: 这块模板改了必须同步客户端 ai.rs 的素材发送规则块 (下一版客户端合入)。
function mediaRulesBlock(media) {
  if (!media.length) return "";
  let hint = "\n\n[可发送资料库, 客户索要资料时按需发送, 只允许发送下面列出的文件]:\n";
  for (const m of media) {
    const tag = m.kind === "image" ? "SEND_IMAGE" : "SEND_FILE";
    hint += `- ${m.filename}: ${m.desc} → [${tag}:${m.path}]\n`;
  }
  const ex = media[0];
  const exTag = ex.kind === "image" ? "SEND_IMAGE" : "SEND_FILE";
  hint +=
    "[发送判定 — 每条客户消息都必须先过这一步, 与回复长短无关]:\n" +
    "第一步: 客户有没有开口要资料? 算「要」的: 提到资料名/文件名 (如\"报价单\"), 或说\"发我一份\"\"发个XX\"\"把XX发来\"\"给我一份\"。\n" +
    "不算「要」的: 只是问价格、问产品、问功能、闲聊 → 只用文字回复, 绝不追加任何标记 (防骚扰铁律, 不能违反)。\n" +
    "第二步: 判定=「要」→ 回复末尾必须追加对应标记: 先换行, 标记单独占一行, 把清单里那个方括号串原样照抄 (一字不改)。\n" +
    "只说\"好嘞这就发你\"却不带标记 = 任务失败 = 骗客户, 绝不允许。标记是回复的一部分, 不是可选项。\n" +
    "判定只看上面清单的文件名: 客户要的与任一文件名相同或明显指同一份 (如\"报价单\"=产品报价单.txt) → 直接发, 不要反问, 不要被知识库内容带偏。\n" +
    "客户要的资料清单里没有 → 回复: 目前没有这份资料, 我让人补上。不追加标记, 绝不编造路径。\n" +
    "学习类资料(不在上表)任何时候都不发送。\n" +
    "示例: 客户说\"把" + ex.filename + "发我一份\" → 你的回复形如 (第一行说法可以自然变化, 第二行标记必须原样照抄):\n" +
    "好嘞 这就发你\n" +
    "[" + exTag + ":" + ex.path + "]";
  return hint;
}

// ---------- 提示词组装 (12-03 老板令参考叮当 ai_reply.py 11-27 缓存重排) ----------
// 恒定块 (人设/身份/示例/表情闸/记事/风格/打字习惯/素材库) 全部排在易变块 (画像/手头的事/
// 最近回复) 之前 —— system 前缀逐拍一致才命中服务商前缀缓存 (叮当实证 cached_frac 70%→96%,
// 输入等效费用 -42%; 上游 qwen/deepseek/glm 均有隐式前缀缓存)。
// ⚠客户端 build_prompt_v2 组装序未动 (本地降级路径流量占比小, 改序需动签名风险大;
//   模板文本仍与 ai.rs 逐字节同步), 需要同序时另改客户端。
function buildSystem(b, media) {
  let sys;
  let haveIdentity = true;
  let builtinPreset = null;
  if (b.persona && typeof b.persona.builtin === "string" && b.persona.builtin) {
    // 出厂人设: 语料库里按 id 解析 (模板不出客户端)。
    // v5.9.27 (老板 9/23 拍板"首装默认通用接待"): 首装 active=pack_common, 该人设不在
    //   corpus presets (其唯一源=base_common 内嵌 persona), 这里补一跳解析, 免得落 40 字兜底。
    const c = loadCorpus() || {};
    const presets = (c.persona && c.persona.presets) || [];
    const baseP = c.packs && c.packs.base_common && c.packs.base_common.persona;
    const p = presets.find((x) => x && x.id === b.persona.builtin)
      || (baseP && baseP.id === b.persona.builtin ? baseP : null);
    builtinPreset = p;
    sys = p && p.system_prompt ? p.system_prompt : PERSONA_FALLBACK;
  } else if (typeof b.persona_text === "string" && b.persona_text.trim()) {
    // 商家自定义人设 (客户端已拼好, 含身份块则 identity 字段为空 → identityBlock 返回 "")
    sys = b.persona_text;
    haveIdentity = false;
  } else {
    sys = PERSONA_FALLBACK;
  }
  if (haveIdentity) sys += identityBlock(b.identity);
  // 2026-12-03: 出厂人设的对话示例 (学语气/长度) — 之前只在界面展示, 从未进提示词
  if (builtinPreset) sys += personaExamples(builtinPreset.examples);
  // 表情教学块 (客户端按会话哈希闸渲染, 原文拼接; 会话内恒定 → 归入缓存稳定前缀)
  if (typeof b.emoji_block === "string" && b.emoji_block) sys += b.emoji_block;
  // 恒定规则 (v5.9.27: 「说话的分寸」并入回复风格头, 不再单列)
  sys += NOTE_RULE;
  // 风格注入 (inject_style_rules 全套; v5.9.27 减法: 推进/称谓/语言并入 STYLE_RULES)
  sys += STYLE_RULES;
  sys += `[你的打字习惯] ${styleVariant(b.chat_id)}\n`;
  // 素材库 (清单极少变, 归入稳定前缀; 块内容与 ai.rs ai_call_media 一致)
  sys += mediaRulesBlock(media);

  // —— 以下为易变块: 缓存稳定前缀到此为止 ——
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
  // 方案B (老板 9/22 "上"): 客户端上报的该联系人最近几条我方回复 —
  //   v5.9.24 措辞改口径: 它是"别复读的对照", 不是"照着聊的范例" (实测原文注入反成话题锚定)。
  //   逐拍必变 → 挪到 system 最末, 紧邻 user 段 (对照作用靠就近性反而更醒目)。
  if (Array.isArray(b.recent_replies) && b.recent_replies.length) {
    sys += "\n\n## 你最近回过的话 (别照抄; 较早的价格/说法仅供参考)\n";
    for (const t of b.recent_replies.slice(0, 3)) {
      if (typeof t === "string" && t.trim()) sys += `- ${t.trim()}\n`;
    }
  }
  return sys;
}

function buildUser(b) {
  // 客户端渲染好的核心动态段 (消息+KB+近况+RAG+时间+天气) 原样作底,
  // pipeline 级 hint (模糊消息/语音口语/快递轨迹) 客户端拼进 user_extra_tail。
  let user = typeof b.user_prompt_core === "string" && b.user_prompt_core
    ? b.user_prompt_core
    : `${b.user_text}\n`;
  if (typeof b.user_extra_tail === "string" && b.user_extra_tail) user += b.user_extra_tail;
  // 2026-12-03: 连续反问冷却 — 与客户端 ai.rs last_reply_asked 同判据。
  //   上一条我方回复以问句收尾 → 本轮先给信息, 不许再用问句勾着对方 (每轮反问是典型机器味)。
  const hist = Array.isArray(b.history) ? b.history : [];
  for (let i = hist.length - 1; i >= 0; i--) {
    const m = hist[i];
    if (!m || m.role !== "assistant") continue;
    const t = String(m.content || "").trim();
    if (t.endsWith("?") || t.endsWith("？")) {
      user += "\n上轮你刚问过对方，这轮先直接接话给信息，不要再用问句结尾\n";
    }
    break;
  }
  return user;
}

// 素材标记提取 + 清单校验 (客户端 extract_media_refs 对应实现; 幻觉路径一律剥除)
// 校验通过的标记**按客户端 watcher 惯例拼回文本尾部** (单独占一行) —
// 发送链路保持与本地组装完全一致: watcher 对最终文本 extract_media_refs → is_sendable_ref 末闸。
// v5.9.26 (老板 9/22 令"哈少用"): 半句尾/句尾孤字哈确定性剥离。
//   只动单个哈且后接句读/结尾; "哈哈"/"哈哈哈" 连串 (玩笑) 与词内哈 (哈士奇/哈利) 一个字不动。
//   与客户端 watcher.rs strip_clause_tail_ha 同判据 (双保险: 老客户端靠这层)。
// v5.9.26 (提示词三遍审查): 成对 markdown 星号剥离。
//   模板里出现过 **必须** 这类强调写法, 模型会模仿着发给客户 —— 微信里看到 **文字** 就是穿帮。
//   只剥成对的 ** (含 __), 不动单个 * (防误伤正常内容); 与客户端同判据 (老客户端靠这层)。
function stripMdStars(t) {
  return String(t).replace(/\*\*/g, "").replace(/__/g, "");
}
function stripClauseTailHa(t) {
  const TAIL = "，,。！!？?~～ 、；;\n";
  let out = "";
  for (let i = 0; i < t.length; i++) {
    const c = t[i];
    if (c === "哈") {
      const prevHa = i > 0 && t[i - 1] === "哈";
      const nextHa = i + 1 < t.length && t[i + 1] === "哈";
      const atTail = i + 1 === t.length || TAIL.indexOf(t[i + 1]) >= 0;
      if (!prevHa && !nextHa && atTail) continue;
    }
    out += c;
  }
  return out.trim();
}
// v5.9.32 (老板 9/25 令"修"): 剥除**整行**的括号自述/内心分析/决策旁白。
//   回归实锤: 收紧 NEED_BOSS 后 glm 偶发把决策依据写成独立成段的括号旁白
//   (c02: "（店里没授权随意降价，不能替老板应承50的折扣）") → 会原样发给客户。
//   只剥"整行以（或(开头且以）或)结尾"的行 (行内正常括号一个字不动, 如"好的（稍等）");
//   与 STYLE_RULES 防自述行构成双保险 (客户端同判据: watcher.rs strip_meta_paren)。
function stripMetaParen(t) {
  const lines = String(t).split("\n");
  const keep = [];
  for (const ln of lines) {
    const s = ln.trim();
    if (s.length > 1 && (s.startsWith("（") || s.startsWith("(")) && (s.endsWith("）") || s.endsWith(")"))) continue;
    keep.push(ln);
  }
  return keep.join("\n").trim();
}

// 2026-12-03 形状闸 (参考叮当 ai_reply.py shape_guard 10/11 事故, 微客版收敛) —
//   小模型偶发把"规划段/复述提示词"整行写进正文 (叮当 journalctl 实锤 ≈5%: "字数限制2-30字，
//   直接答：" 这类模板里不存在的复述)。发给客户=穿帮。处置: 整行丢弃含泄漏标记的行;
//   "回复：X" 行首标签由 stripAiFlavor 剥标签保留 X; 全部剥空由下方 "嗯嗯 是呢" 兜底接住。
//   标记只收"客户窗口绝不合法"的词 (带冒号的收带冒号, 防"直接答应他"这类正常话误伤)。
//   ⚠ 与客户端 reply_pipeline.rs strip_scaffold_lines 同判据, 改一边必须同步另一边。
function dropScaffoldLines(t) {
  const MARKERS = ["知识库参考", "字数限制", "直接答：", "直接答:", "作为客服", "仿写：", "回复如下"];
  const lines = String(t).split("\n").filter((ln) => !MARKERS.some((m) => ln.includes(m)));
  return lines.join("\n").trim();
}

// 2026-12-03: 出口去 AI 腔 (确定性) — 与客户端 reply_pipeline.rs strip_ai_flavor 同判据。
//   ① 中文分号 → 空格 (真人微信不打分号, 留着就是汇报体)
//   ② 行首客服套词剥离 ("关于您咨询的问题，"/"好的呢，"/"没问题的，"/"这边为您"…
//      及形状闸配套的 "回复：" 标签: 只剥标签保留正文)
//   ③ 连续空格收口。只剥行首, 句中正常用词不动 (防误伤"这样没问题")。
function stripAiFlavor(t) {
  const LEADING = [
    "关于您咨询的问题，", "关于您咨询的问题,", "关于这个问题，", "关于这个问题,",
    "好的呢，", "好的呢 ", "没问题的，", "没问题的 ", "这边为您", "为您", "回复：", "回复:",
  ];
  const out = String(t).split("\n").map((raw) => {
    let line = raw.replace(/；/g, " ");
    let t2 = line.replace(/^\s+/, "");
    for (const p of LEADING) {
      if (t2.startsWith(p)) { line = t2.slice(p.length); break; }
    }
    t2 = line.replace(/^\s+/, "");
    if (t2.startsWith("这边")) {
      const rest = t2.slice(2);
      if (rest.startsWith("帮") || rest.startsWith("给") || rest.startsWith("看")) line = rest;
    }
    return line.replace(/ {2,}/g, " ").replace(/\s+$/, "");
  });
  return out.join("\n").trim();
}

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
    productLineOf, // 2026-11-28 双产品线: 档位查询/额度账本按线隔离 (缺省 weike 零回退)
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
      const pa = await getUserPlanActive(uid, tok, productLineOf(req)); // 按线查证 (缺省 weike)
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
      // 方案B (老板 9/22 "上"): 最多 3 条 × 100 字, 客户端已截好这里只兜底
      const recentReplies = Array.isArray(b.recent_replies)
        ? b.recent_replies.filter((x) => typeof x === "string" && x.trim()).slice(0, 3).map((x) => x.trim().slice(0, 100))
        : [];

      const userId = req.user.user_id;
      const token = (req.headers.authorization || "").replace(/^Bearer\s+/i, "");
      const productLine = productLineOf(req); // 缺省 weike (双线分账)
      const planActive = await getUserPlanActive(userId, token, productLine);
      if (licenseBlocked(res, planActive)) {
        console.warn(`[LICENSE] uid=${userId} line=${productLine} 硬停 brain.decide (reason=${planActive.reason || "inactive"})`);
        return;
      }
      const qr = quota.consume(userId, planActive.plan, planActive.active, planActive.activatedAt, productLine);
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
          { ...b, profile_ai: profileAi, profile_user: profileUser, emoji_block: emojiBlock, ledger_topics: ledgerTopics, recent_replies: recentReplies },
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

        // v5.9.24c: 带素材清单的轮次强制升 qwen3.8-flash — 9/21 素材规则 6/6 稳定是在 3.8 实测的,
        //   9/22 降本切 3.7 后回归复测出现"问价误挂标记/口头承诺"概率性抬头 (规则遵守是模型能力活)。
        //   只有传了素材清单的请求变贵一档 (占比小, 成本可控), 纯问答轮留在 3.7 省钱。
        const upstream = await callUpstreamAI(messages, {
          model: media.length ? (process.env.BRAIN_STRICT_MODEL || "qwen3.8-flash") : UPSTREAM_MODEL,
          max_tokens: DEFAULT_MAX_TOKENS,
          temperature: 0.7,
        });
        const raw =
          (upstream && upstream.choices && upstream.choices[0] && upstream.choices[0].message && upstream.choices[0].message.content && upstream.choices[0].message.content.toString()) || "";
        if (!raw.trim()) {
          // 空回复: 退款, 让客户端走本地降级链 (与 chat 空内容同危害)
          try { quota.refund(userId, productLine); } catch (_) {}
          return res.status(502).json({ success: false, error: "empty_content", message: "AI 服务暂时不可用, 本次未消耗额度, 请稍后重试" });
        }
        let { text, media_refs } = extractAndValidateMedia(raw, media);
        // v5.9.24c 服务端末闸 (确定性): 纯询价/闲聊轮模型偶发概率性误挂素材标记 (9/21 流程规则
        //   在 qwen3.8 实测 6/6+0误发, 9/22 切 3.7 后回归复测出现问价误发) — 防骚扰是老板铁律,
        //   确定性闸比提示词可靠。判定词 = 素材规则里「算要」的口径 (提文件名 / 发我|来一份类措辞)。
        const ASK_RE = /发我|发个|发份|发一[下份]?|发来|发过|发吧|给我|来一?份|上(?:一)?份|整一份|报个价|报价单|价格表|清[单表]|资料|文件|手册|样本|案例/;
        if (media_refs.length && !ASK_RE.test(userText)) {
          console.warn("[SPAM-GUARD] uid=" + userId + " 非索要轮误挂标记×" + media_refs.length + " 已剥除: user=" + userText.slice(0, 24));
          text = text.replace(/\n?\[(SEND_FILE|SEND_IMAGE):[^\]\n]+\]/g, "").trim();
          media_refs = [];
        }
        text = dropScaffoldLines(text); // 12-03 形状闸: 规划段/复述提示词整行拦 (参考叮当 shape_guard)
        text = stripMetaParen(text);
        text = stripClauseTailHa(stripMdStars(text));
        text = stripAiFlavor(text);
        if (!text.trim()) { text = "嗯嗯 是呢"; } // 剥空兜底: 绝不给客户发空白
        console.log(`[BRAIN] uid=${userId} OK chars=${raw.length} media=${media_refs.length}/${media.length} hist=${history.length}`);
        // v5.9.25: model 如实回报 (glm 主通道/qwen 回退/deepseek 备胎走的哪个, 上游体里有)
        res.json({ success: true, text, media_refs, usage: (upstream && upstream.usage) || null, model: (upstream && upstream.model) || UPSTREAM_MODEL });
      } catch (e) {
        console.error(`[BRAIN] ERROR: ${e.message}`);
        try { quota.refund(userId, productLine); } catch (_) {}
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

  // 4) [BRAIN-EMBED-V1] 2026-11-13 企微桥线知识库语义向量 (老板令「上 embedding, 完全复刻叮当」＝叮当 ai_embedding.py 同款:
  //    qwen3.7-text-embedding-flash 512 维, 桥侧 cosine≥0.50/懒重建/失败静默降级关键词路)。
  //    与 /api/embed 同核心 (deps.embedViaKeyPool) 同闸 (auth + license 402), 批量上限 10 (叮当 BATCH=10);
  //    embedding 是索引类调用不消耗回复条数 (同 /api/embed 口径, 不走 quota)。
  r.post("/api/brain/embed", authMiddleware, rateLimit, async (req, res) => {
    try {
      const texts = (req.body || {}).texts;
      if (!Array.isArray(texts) || texts.length === 0) {
        return res.status(400).json({ success: false, error: "texts 必填" });
      }
      if (texts.some((t) => typeof t !== "string" || t.length === 0 || t.length > 2048)) {
        return res.status(400).json({ success: false, error: "texts 每个 1-2048 字" });
      }
      if (texts.length > 10) {
        return res.status(400).json({ success: false, error: "texts 最多 10 条/次" });
      }
      const uid = req.user.user_id;
      const token = (req.headers.authorization || "").replace(/^Bearer\s+/i, "");
      const pa = await getUserPlanActive(uid, token, productLineOf(req)); // 按线查证 (缺省 weike)
      if (licenseBlocked(res, pa)) {
        console.warn(`[LICENSE] uid=${uid} 硬停 brain.embed (reason=${pa.reason || "inactive"})`);
        return;
      }
      const out = await deps.embedViaKeyPool(texts, 512);
      res.json({ success: true, model: "qwen3.7-text-embedding-flash", dimension: 512, vectors: out.vectors, usage: out.usage || null });
    } catch (e) {
      console.error("[BRAIN-EMBED] ERROR:", e.message);
      res.status(503).json({ success: false, error: e.message });
    }
  });

  return r;
}

module.exports = { makeBrainRouter, loadConfig, loadCorpus };
