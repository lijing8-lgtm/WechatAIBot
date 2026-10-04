// wechatbot-gzh P3 (2026-09-30): 公众号多租户云桥 —— 租户路由 + auth 快照热加载 + 三层知识(租户KB/行业包/纯AI) + 额度同池 + 送达退款
// v5.9.50 (2026-09-29): +企业微信-微信客服(kf)回调通道 —— /qy/callback 验签解密(qy_crypt.js) + kf_msg_or_event 异步拉取/回复 + cursor 持久化。
//   接口真值=docs/gzh-p1-contract-20260930.md §7; 判据移植=kb_engine.js (客户端 kb_matcher.rs 关键词路)
// v5.9.51 (2026-09-30): +企微两段式自动绑定(契约 qy-autobind-contract-20260930 §4) —— pending 租户 GET 解出 receiveid→auth /internal/gzh/qy_bind 回填; POST 一律 403。
// v5.9.54 (2026-10-04): +客户联系营销(客户群发 add_msg_template / 客户朋友圈 add_moment_task) —— 官方合规: API建任务→员工App确认,
//   每客户每月4条(腾讯红线, 不可绕)。token 走 auth /internal/gzh/qy_external_token (AI自动回复应用, 与 kf 分权);
//   租户配置 moment_enabled/moment_texts/moment_sender/moment_wday(-1=每天)/moment_hour; 手动口 POST /internal/qy/moment|groupmsg。
//   脉络: P0 管道(d33fa09)→P1 AI直答(18a6dbd)→P2 转人工卡片(d16440a)→P3 产品化→企微kf(v5.9.50)。
//   铁律沿用: 5s 窗口硬超时 4200ms·100%必回(超时/故障兜底话术)·XML 解析 indexOf 版(正则反斜杠会被传输链剥掉, 9/30 踩坑勿改回)·
//   内网 HTTP 一律核心 http.request(全局 fetch 拦 6000 端口=bad port, 9/30 线上实锤)·企微推送先回 "success" 再干活(连续10分钟不应答=配置被标异常)。
const http = require("http");
const https = require("https");
const crypto = require("crypto");
const fs = require("fs");
const { searchKb } = require("./kb_engine");
const qyc = require("./qy_crypt");

const PORT = parseInt(process.env.GZH_PORT || "6010", 10);
const LOG = process.env.GZH_LOG || "/var/log/wechatbot-gzh.log";
const AUTH_URL = process.env.GZH_AUTH_URL || "http://127.0.0.1:4460";
const AI_ORIGIN = process.env.GZH_AI_ORIGIN || "http://127.0.0.1:6000";
const AI_CHAT_URL = AI_ORIGIN + "/api/gzh/chat";
const INTERNAL_TOKEN = process.env.GZH_INTERNAL_TOKEN || process.env.GZH_AI_TOKEN || "";
const AI_DEADLINE_MS = parseInt(process.env.GZH_AI_DEADLINE_MS || "4200", 10);
const SNAP_TTL_MS = parseInt(process.env.GZH_SNAPSHOT_TTL_MS || "300000", 10);
const RATE_PER_MIN = parseInt(process.env.GZH_RATE_PER_MIN || "30", 10);
const SELF_ORIGINAL_ID = process.env.GZH_SELF_ORIGINAL_ID || "gh_bc28fb7dbe5b"; // 自营号原始ID(公开值)
// legacy 兜底垫: auth 未迁完/宕机时自营号仍能回(自营行进快照后此垫仅保险)
const SELF_TOKEN = process.env.GZH_TOKEN || "";
const SELF_KEFU_PICURL = process.env.GZH_KEFU_PICURL || "";
const SELF_KEFU_URL = process.env.GZH_KEFU_URL || "";
// v5.9.50 企微 kf 通道: qyapi 源(官方 https; 测试注入 http 源) / cursor 落盘文件(与 server.js 同目录)
const QYAPI_ORIGIN = process.env.GZH_QYAPI_ORIGIN || "https://qyapi.weixin.qq.com";
const QY_STATE_FILE = process.env.GZH_QY_STATE || __dirname + "/qy_state.json";
const QY_TIMEOUT_MS = 8000; // qyapi 出站硬超时(本仓库规矩: 核心 http/https, 不用第三方库)
// v5.9.51 两段式自动绑定(契约§4): qywx 租户 original_id 以此前缀开头 = pending(待企微校验回填); corpid 格式闸同 auth GZH_CORPID_RE
const QY_PENDING_PREFIX = "ww-pending-";
const QY_CORPID_RE = /^(ww[A-Za-z0-9_-]{8,32}|wp[A-Za-z0-9_-]{6,32})$/; // 10/4: +wp 新格式 (代开发授权返回 wp 开头 32 位企业ID), 同 auth GZH_CORPID_RE
// v5.9.53 企业微信第三方应用(suite)通道 (10/2 服务商认证通过): 指令回调 /qy/suite + 数据回调 /qy/suite/data,
//   解密用 suite 级 Token/AESKey (env), 租户按 corpid 定位; 未配置 = 两条路由 404, 存量自建应用通道零影响。
//   指令回调 receiveid 形态 (suiteid vs 服务商corpid) 以真枪为准 → GET/POST 均过白名单 {SUITE_ID, SUITE_PROVIDER_CORPID}。
const SUITE_TOKEN = process.env.GZH_SUITE_TOKEN || "";
const SUITE_AESKEY = process.env.GZH_SUITE_AESKEY || "";
const SUITE_ID = process.env.GZH_SUITE_ID || "";
const SUITE_PROVIDER_CORPID = process.env.GZH_PROVIDER_CORPID || "";
const SUITE_ON = !!(SUITE_TOKEN && SUITE_AESKEY);
// v5.9.53 代开发应用模板(tpl)回调: 指令回调(票据+授权事件)。v5.9.56 补数据回调落地(一条龙):
//   代开发应用的消息/事件由企微推给「模板数据回调URL」(客户侧零配置), /qy/tpl 无 InfoType 分流 + /qy/tpl/data 专用路双保险。
const TPL_TOKEN = process.env.GZH_TPL_TOKEN || "";
const TPL_AESKEY = process.env.GZH_TPL_AESKEY || "";
const TPL_ON = !!(TPL_TOKEN && TPL_AESKEY);
function suiteRidOk(rid) {
  return rid === SUITE_ID || rid === SUITE_PROVIDER_CORPID || rid === (process.env.GZH_TPL_ID || "");
}

function log(s) { fs.appendFileSync(LOG, new Date().toISOString() + " " + s + "\n"); }

// ── 自营默认文案 (10/1 老板令「你修复」: 自营号旧人设 + 此处兜底行都修; 快照到位后作为 config 缺省仍对所有租户生效) ──────────
// 事实对齐 GzhKb 租户7 26条 (官网原文核对): 叮当小宝CS(非"叮咚")/智检卫士仅淘宝个人店(非淘宝+天猫)/微客AI四档价格(488是无限版月卡, 年卡从408起)。
const SELF_SYSTEM_PROMPT = [
  "你是「由杉信息软件」微信公众号的AI客服，帮商家解答自家四款产品。",
  "【微客AI助手】桌面AI自动回复软件（Windows 10/11）。微信等聊天平台 7×24 小时自动回复客户消息，客户感知不到机器人。价格：体验版免费7天(含500条)；标准版68元/月(季168/年408)；专业版238元/月(季588/年1428)；无限版488元/月(季1180/年2980)不限量；加油包19.8元700条。官网 dingdang.asia 微客AI下载页。",
  "【叮当小宝CS】电商多平台AI客服（Windows）。千牛(淘宝/天猫)、拼多多、抖音小店、京东、快手小店、闲鱼、微信小店共7大平台自动接待：买家消息AI秒回，商品资料（图片+文案）自动学习，Excel知识库导入，需人工的场景有转人工面板。价格只有体验版免费7天(含700条)能说，其余引导官网或回复「人工」报价。",
  "【智检卫士】淘宝商品合规预检工具（Windows 5.2.x）。目前仅支持淘宝个人店铺（天猫等暂不支持）。本地OCR扫描商品标题、主图、详情图里的违规词/极限词/广告法风险词，出检测报告，上架前扫雷防违规扣分。价格只有月卡48/季卡128/年卡398（不限检测次数）能说。官网 shaicheck.asia。",
  "【企业微信/公众号自动回复】云端客服服务，不用装软件：网页端绑定公众号或企业微信「微信客服」，常见问答录进知识库后 AI 自动回复。价格和微客AI助手一致（标准68/专业238/无限488元每月，年卡约半年价）。",
  "四款都是上海由杉信息技术中心的产品。价格只有上面写了的才能说；没写的一律不要编，引导官网或回复「人工」报价。",
  "回答规则：",
  "- 中文，口语化，先给结论，总字数控制在120字内。",
  "- 只根据上面事实回答，不编造功能与价格；拿不准就说官网或回复「人工」。",
  "- 绝不提及自己是AI模型/大语言模型，你就是公众号客服助手。",
  "- 涉及退款、投诉、故障、合作代理 → 引导回复「人工」。",
].join("\n");

// ── 自营专用报价/官网兜底 (10/2 老板令「我公司的人设、知识库不要预设给每个用户」):
//    这套带微客AI报价/官网的内容只属于自营号 (SELF_ORIGINAL_ID 行), 客户租户一律走下方中性 DEFAULT_*。 ──────────
const SELF_FALLBACKS = [
  { keys: ["投诉", "退款", "退货", "故障", "坏了", "用不了"],
    reply: "好的，已记录您的问题，客服会在工作时间跟进（官网 dingdang.asia 也可联系我们）。" },
  { keys: ["价格", "多少钱", "收费", "费用", "定价", "月卡", "季卡", "年卡"],
    reply: "微客AI助手：体验版免费7天(含500条)；标准版68元/月、专业版238元/月、无限版488元/月（年卡约为半年价），可加购加油包19.8元700条。详情见官网 dingdang.asia" },
  { keys: ["下载", "官网", "购买", "试用", "体验", "注册"],
    reply: "官网 dingdang.asia 可免费下载，微客AI助手注册即送7天免费试用。" },
  { keys: ["功能", "是什么", "能干什么", "干嘛的", "介绍", "微信回复", "自动回复", "外挂", "封号"],
    reply: "微客AI助手是微信客服AI自动回复工具：电脑装好后AI学习你的知识库和商品资料，客户消息自动秒回，敏感场景转人工。合规拟人形态，不涉及协议外挂。详情官网 dingdang.asia" },
  { keys: ["代理", "加盟", "合作", "渠道"],
    reply: "渠道合作欢迎！回复「人工」留下联系方式，或直接到官网 dingdang.asia 洽谈。" },
];
const SELF_DEFAULT_FALLBACK_TEXT = "收到！有问题直接描述就行，回复「人工」可转客服。产品信息见官网 dingdang.asia";

// 客户租户通用兜底 (10/2 老板令): 全中性——零我司产品名/报价/官网; 商家自己的卖点由商家在控制台自配。
const DEFAULT_FALLBACKS = [
  { keys: ["投诉", "退款", "退货", "故障", "坏了", "用不了"],
    reply: "好的，已记录您的问题，客服会尽快跟进处理；回复「人工」可更快对接。" },
  { keys: ["价格", "多少钱", "收费", "费用"],
    reply: "价格方面我帮您记录啦，客服会给您详细说明；回复「人工」可更快对接。" },
];
// 裸"客服"误杀教训(9/30): HUMAN_KEYS 只收明确意向词
const DEFAULT_HUMAN_KEYS = ["人工", "转人工", "客服微信", "加微信", "找客服", "真人"];
const DEFAULT_SUBSCRIBE = "您好，欢迎咨询～有什么问题直接发文字就行，回复「人工」可转人工客服。"; // 10/1 老板令: 空欢迎语默认中性化(旧=我们推广文案会发给客户的客户); 自租户自配不受影响
const DEFAULT_FALLBACK_TEXT = "收到！有问题直接描述就行，回复「人工」可转客服。";
const DEFAULT_IMAGE_NOTE = "图片收到啦～目前先用文字把问题说清楚，我能更快帮到您（回复「人工」可转客服）。";
const DEFAULT_EXPIRED_REPLY = "本号智能客服服务已到期暂停，有事留言客服会跟进。";
const DEFAULT_QUOTA_REPLY = "今天的自动回复额度用完啦，明天恢复；急事回复「人工」。";
// 通用客服人设 (2026-10-01 补实现): 控制台调教卡承诺「留空 = 用微客AI内置通用客服人设」,
//   但桥此前 cfg.system_prompt 缺省 "" → 系统提示为空, 知识库未命中的问题直接暴露底层模型身份
//   (真机实测: 客户问"你好" → AI 答"我是GLM/Z.ai训练的大语言模型"=穿帮)。人设包含:
//   身份(商家客服, 绝不自称 AI/模型)、只依据知识库回答、不确定转人工 — 与"绝不提机器人"公司铁律一致。
const DEFAULT_SYSTEM_PROMPT = [
  "你是本店的在线客服助手，代表店铺接待客户咨询。",
  "回答规则：",
  "- 礼貌、口语化、简洁，一般不超过 120 字，先给结论。",
  "- 只依据提供的知识库回答；知识库没有的一律不编，回复「这个我帮您确认一下，回复\"人工\"可以转人工客服」。",
  "- 绝不提及自己是 AI、大语言模型、机器人或任何模型名称；你就是本店客服。",
  "- 投诉、故障、退款、合作加盟 → 引导客户回复「人工」。",
].join("\n");

// ── 租户快照 (auth /internal/gzh/snapshot) ─────────────────────────────────────
let snap = { version: -1, ts: 0, byOriginal: new Map(), byCode: new Map(), count: 0 };
let snapFetching = null;

// 自营兜底行: auth 未 seed/宕机时自营号仍能接客(冷启动就必须存在, 不能等快照成功才有)。
// 快照到位后若含自营行则以快照为准(此垫只补空缺); user_id=0 → ai 侧免闸免账。
function selfFallbackRow() {
  return {
    code: "self", original_id: SELF_ORIGINAL_ID, user_id: 0, msg_token: SELF_TOKEN,
    cfg: { system_prompt: SELF_SYSTEM_PROMPT, kefu_picurl: SELF_KEFU_PICURL, kefu_url: SELF_KEFU_URL,
           subscribe_text: DEFAULT_SUBSCRIBE, human_keys: DEFAULT_HUMAN_KEYS, fallbacks: SELF_FALLBACKS,
           default_fallback: SELF_DEFAULT_FALLBACK_TEXT, image_note: DEFAULT_IMAGE_NOTE, industry: "",
           expired_reply: DEFAULT_EXPIRED_REPLY, quota_reply: DEFAULT_QUOTA_REPLY },
    kb: [],
  };
}
if (SELF_TOKEN) { const t = selfFallbackRow(); snap.byOriginal.set(t.original_id, t); if (t.code) snap.byCode.set(t.code, t); snap.count = snap.byOriginal.size; }

function normalizeTenant(raw) {
  // null/空串/错类型 config 值一律剔掉回落到缺省 (客户网页填崩了也不能让桥崩——100%必回铁律)
  const clean = {};
  for (const [k, v] of Object.entries(raw.config || {})) if (v != null && v !== "") clean[k] = v;
  const cfg = Object.assign({
    system_prompt: "", subscribe_text: DEFAULT_SUBSCRIBE, human_keys: DEFAULT_HUMAN_KEYS,
    kefu_picurl: "", kefu_url: "", fallbacks: DEFAULT_FALLBACKS, default_fallback: DEFAULT_FALLBACK_TEXT,
    industry: "", image_note: DEFAULT_IMAGE_NOTE, expired_reply: DEFAULT_EXPIRED_REPLY, quota_reply: DEFAULT_QUOTA_REPLY,
  }, clean);
  if (!Array.isArray(cfg.human_keys) || !cfg.human_keys.every((x) => typeof x === "string")) cfg.human_keys = DEFAULT_HUMAN_KEYS;
  if (!Array.isArray(cfg.fallbacks) || !cfg.fallbacks.every((f) => f && Array.isArray(f.keys) && typeof f.reply === "string")) cfg.fallbacks = DEFAULT_FALLBACKS;
  if (typeof cfg.system_prompt !== "string") cfg.system_prompt = "";
  // 空人设回落通用客服人设 (2026-10-01): 空系统提示会让模型暴露身份 (真机: "我是GLM...").
  //   仍走 cfg.system_prompt 同一字段 — askAI 消费点零改动。
  if (!cfg.system_prompt.trim()) cfg.system_prompt = DEFAULT_SYSTEM_PROMPT;
  const kb = (raw.kb || []).map((e) => ({ q: e.q, a: e.a, keywords: e.keywords, priority: (e.priority == null ? 10 : e.priority), channels: (e.channels == null ? "gzh" : String(e.channels)) }));
  // 发送素材 (2026-10-01 老板令对齐桌面端): 快照只下元数据 (内容走 /internal/gzh/media/:id 单取);
  //   条数与 auth 侧闸同量级 (≤10), 这里再截一刀防快照被塞超。
  const media = (raw.media || [])
    .filter((m) => m && m.filename && m.id)
    .slice(0, 10)
    .map((m) => ({ id: m.id | 0, filename: String(m.filename), kind: m.kind === "image" ? "image" : "file", kb_q: String(m.kb_q || "") }));
  // v5.9.50 企微行: kind=qywx 时 original_id=corpid、aes_key=EncodingAESKey(43位); msg_token 同字段=回调 Token
  // v5.9.53: auth_mode=suite 行 (第三方应用授权) 解密走全局 suite key, 不用租户级 aes_key/token
  const kind = raw.kind === "qywx" ? "qywx" : "gzh";
  const aes_key = typeof raw.aes_key === "string" ? raw.aes_key : "";
  const auth_mode = raw.auth_mode === "suite" ? "suite" : raw.auth_mode === "tpl" ? "tpl" : "self"; // 10/4 +tpl (v5.9.56 前被归一成 self, tpl 数据回调永远 NO_TENANT)
  return { code: raw.code, original_id: raw.original_id, user_id: raw.user_id | 0, msg_token: raw.msg_token, cfg, kb, media, kind, aes_key, auth_mode };
}

function installSnapshot(j) {
  if (!j || !Array.isArray(j.tenants)) throw new Error("bad_snapshot"); // 契约§4只定 tenants 形状, 不要求 success 字段
  const byOriginal = new Map(), byCode = new Map();
  for (const raw of j.tenants) {
    if (!raw.original_id) continue;
    const t = normalizeTenant(raw);
    byOriginal.set(t.original_id, t);
    if (t.code) byCode.set(t.code, t);
  }
  const self = byOriginal.get(SELF_ORIGINAL_ID);
  if (!self && SELF_TOKEN) byOriginal.set(SELF_ORIGINAL_ID, selfFallbackRow());
  else if (self) {
    if (!self.cfg.system_prompt) self.cfg.system_prompt = SELF_SYSTEM_PROMPT;
    if (!self.cfg.kefu_picurl && SELF_KEFU_PICURL) self.cfg.kefu_picurl = SELF_KEFU_PICURL;
    if (!self.cfg.kefu_url && SELF_KEFU_URL) self.cfg.kefu_url = SELF_KEFU_URL;
    // 自营号兜底补自营版 (10/2 老板令): normalizeTenant 对没写 fallbacks 的行注入中性 DEFAULT_*;
    //   自营 config 没写这些键 —— 用引用相等识别"注入的中性默认"换回自营报价版; 自带自定义的不动。
    if (self.cfg.fallbacks === DEFAULT_FALLBACKS) self.cfg.fallbacks = SELF_FALLBACKS;
    if (self.cfg.default_fallback === DEFAULT_FALLBACK_TEXT) self.cfg.default_fallback = SELF_DEFAULT_FALLBACK_TEXT;
  }
  // |0 会把 >2^31 的快照版本截成负数 (auth 2026-10-01 起 = MAX(KbVersion)×1e9+行数×1000+素材数,
  //   KbVersion≥3 就溢出 int32) → 只做日志/health 用, 但截负数会掩盖"版本在涨"的判读。收敛为有限数校验:
  //   非有限数才回落 0, 其余原样保留 (JS number 安全整数范围内足够)。
  const snapVer = Number.isFinite(Number(j.version)) ? Number(j.version) : 0;
  snap = { version: snapVer, ts: Date.now(), byOriginal, byCode, count: byOriginal.size };
  log(`SNAP_OK v=${snap.version} tenants=${snap.count}`);
}

function fetchSnapshot() {
  if (snapFetching) return snapFetching;
  snapFetching = httpGetJson(AUTH_URL + "/internal/gzh/snapshot", { Authorization: "Bearer " + INTERNAL_TOKEN }, 3000)
    .then((r) => { if (r.status !== 200) throw new Error("snap_http_" + r.status); installSnapshot(JSON.parse(r.body)); })
    .catch((e) => log("SNAP_FAIL " + String(e.message).slice(0, 120)))
    .finally(() => { snapFetching = null; });
  return snapFetching;
}
function ensureSnapshot() { // 30s 心跳: 过期即拉, 失败保留旧快照(绝不因 auth 抖动停回复)
  if (Date.now() - snap.ts >= SNAP_TTL_MS) fetchSnapshot();
}
setInterval(ensureSnapshot, 30 * 1000).unref();

function findTenant(originalId, code) {
  return snap.byOriginal.get(originalId || "__") || (code ? snap.byCode.get(code) : undefined);
}

// ── 行业包 (ai /internal/gzh/corpus?pack=; 数据源=cloud-brain corpus.json, 不建第二份) ──
const packCache = new Map(); // pack名 -> {entries, ts}
const PACK_TTL_MS = 3600 * 1000;
async function packEntries(name) { // name: base_common / industry_x
  const c = packCache.get(name);
  if (c && Date.now() - c.ts < PACK_TTL_MS) return c.entries;
  try {
    const r = await httpGetJson(AI_ORIGIN + "/internal/gzh/corpus?pack=" + encodeURIComponent(name), { Authorization: "Bearer " + INTERNAL_TOKEN }, 3000);
    if (r.status !== 200) throw new Error("corpus_http_" + r.status);
    const j = JSON.parse(r.body);
    const entries = (j.entries || j.pack?.entries || []).map((e) => ({ q: e.q, a: e.a, keywords: e.keywords, priority: Math.min(e.priority | 0, 5) })); // 包内 priority 封顶5 < 租户10, 同分租户胜
    packCache.set(name, { entries, ts: Date.now() });
    return entries;
  } catch (e) {
    log("PACK_MISS " + name + " " + String(e.message).slice(0, 80));
    return c ? c.entries : []; // 拉新失败用旧包继续答
  }
}

// ── 会话记忆: (tenant|openid) -> msgs, TTL 30min, 滑窗8条 ─────────────────────
const SESSION_TTL_MS = 30 * 60 * 1000, SESSION_WINDOW = 8, SESSION_MAX = 4000;
const sessions = new Map();
function getSession(key) {
  const now = Date.now();
  for (const [k, v] of sessions) if (now - v.ts > SESSION_TTL_MS) sessions.delete(k);
  let s = sessions.get(key);
  if (!s) { s = { msgs: [], ts: now }; sessions.set(key, s); }
  if (sessions.size > SESSION_MAX) {
    for (const k of [...sessions.keys()].slice(0, SESSION_MAX >> 1)) if (k !== key) sessions.delete(k);
  }
  s.ts = now;
  return s;
}
function pushMsg(s, role, content) {
  s.msgs.push({ role, content });
  if (s.msgs.length > SESSION_WINDOW) s.msgs = s.msgs.slice(-SESSION_WINDOW);
}

// ── 每租户限速 30/min (超限走本地兜底, 不烧 AI 不排队) ─────────────────────────
const rlBuckets = new Map();
function rlHit(code) {
  const now = Date.now();
  let b = rlBuckets.get(code);
  if (!b || now - b.start > 60 * 1000) { b = { start: now, n: 0 }; rlBuckets.set(code, b); }
  if (rlBuckets.size > 2000) rlBuckets.clear();
  b.n += 1;
  return b.n > RATE_PER_MIN;
}

// ── XML: indexOf 解 CDATA (勿改回正则) ──────────────────────────────────────────
function pick(xml, tag) {
  const open = "<" + tag + ">", close = "</" + tag + ">";
  const i = xml.indexOf(open);
  if (i < 0) return null;
  const j = xml.indexOf(close, i);
  let v = xml.slice(i + open.length, j < 0 ? xml.length : j);
  if (v.startsWith("<![CDATA[")) v = v.slice(9, v.lastIndexOf("]]>"));
  return v.trim();
}
function checkSig(token, signature, timestamp, nonce) {
  const arr = [token, timestamp || "", nonce || ""].sort();
  return crypto.createHash("sha1").update(arr.join(""), "utf8").digest("hex") === signature;
}
function textReply(from, to, content) {
  const safe = String(content).replace("]]>", "]]&gt;").slice(0, 600);
  return "<xml><ToUserName><![CDATA[" + from + "]]></ToUserName><FromUserName><![CDATA[" + to + "]]></FromUserName>"
    + "<CreateTime>" + Math.floor(Date.now() / 1000) + "</CreateTime><MsgType><![CDATA[text]]></MsgType>"
    + "<Content><![CDATA[" + safe + "]]></Content></xml>";
}
// 图文被动回复(未认证号转人工正解, 9/30 实查): 素材库 CDN 永久链当封面
function newsReply(from, to, title, desc, picUrl, url) {
  const x = (s) => String(s).replace("]]>", "]]&gt;");
  return "<xml><ToUserName><![CDATA[" + x(from) + "]]></ToUserName><FromUserName><![CDATA[" + x(to) + "]]></FromUserName>"
    + "<CreateTime>" + Math.floor(Date.now() / 1000) + "</CreateTime><MsgType><![CDATA[news]]></MsgType><ArticleCount>1</ArticleCount><Articles><item>"
    + "<Title><![CDATA[" + x(title) + "]]></Title><Description><![CDATA[" + x(desc) + "]]></Description>"
    + "<PicUrl><![CDATA[" + x(picUrl) + "]]></PicUrl><Url><![CDATA[" + x(url) + "]]></Url>"
    + "</item></Articles></xml>";
}
function humanReply(t, from, to) {
  const c = t.cfg;
  if (c.kefu_picurl) return newsReply(from, to, "人工客服微信二维码", "点开图片长按识别，加客服微信直接聊", c.kefu_picurl, c.kefu_url || c.kefu_picurl);
  return textReply(from, to, "客服二维码正在配置中，急事可先联系官网，或稍后回复「人工」再试一次。");
}
function localAnswer(t, text) {
  for (const f of t.cfg.fallbacks) if (f.keys.some((k) => text.includes(k))) return f.reply;
  return null;
}

// ── 内网 HTTP: 核心 http (禁全局 fetch, 6000=bad port 血案) ──────────────────
function httpGetJson(url, headers, timeoutMs) {
  return new Promise((resolve, reject) => {
    const u = new URL(url);
    const req = http.get({ hostname: u.hostname, port: u.port || 80, path: u.pathname + u.search, headers, timeout: timeoutMs }, (res) => {
      let body = ""; res.on("data", (c) => (body += c)); res.on("end", () => resolve({ status: res.statusCode, body }));
    });
    req.on("error", reject);
    req.on("timeout", () => req.destroy(new Error("gzh_get_timeout")));
  });
}
function httpPostJson(url, headers, payload, timeoutMs) {
  return new Promise((resolve, reject) => {
    const u = new URL(url);
    const data = JSON.stringify(payload);
    const req = http.request(
      { hostname: u.hostname, port: u.port || 80, path: u.pathname + u.search, method: "POST",
        headers: Object.assign({ "Content-Type": "application/json", "Content-Length": Buffer.byteLength(data) }, headers),
        timeout: timeoutMs },
      (res) => { let body = ""; res.on("data", (c) => (body += c)); res.on("end", () => resolve({ status: res.statusCode, body })); }
    );
    req.on("error", reject);
    req.on("timeout", () => req.destroy(new Error("gzh_ai_timeout_" + timeoutMs + "ms")));
    req.end(data);
  });
}

// ── AI 调用: 三层来源 = 租户KB ∪ 行业包 (同分池) → InPrompt → 纯AI ──────────────
// channel(v5.9.50): KB 池渠道闸——条目 channels 须含本路由渠道; 未标 channels 历史默认仅 gzh(qywx 需显式打标)。
async function askAI(t, openid, text, channel) {
  const ch = channel || "gzh";
  const key = (t.code || t.original_id) + "|" + openid;
  const s = getSession(key);
  pushMsg(s, "user", text);
  const pool = t.kb.filter((e) => String(e.channels || "gzh").split(",").includes(ch))
    .concat(await packEntries("base_common"), t.cfg.industry ? await packEntries("industry_" + t.cfg.industry) : []);
  let sys = t.cfg.system_prompt;
  const hits = searchKb(pool, text, 3);
  if (hits.length) {
    sys += "\n\n【知识库命中，优先据此回答（与提问无关的条目忽略）】\n" + hits.map((h) => "Q: " + h.q + "\nA: " + h.a).join("\n");
    log(`KB_HIT ${t.code} n=${hits.length} top=${hits[0].score.toFixed(2)}`);
  }
  // 发送素材清单 + 判定规则 (2026-10-01 老板令「发送文件对齐桌面端」)。
  //   模板与桌面端 ai.rs media_hint / 云端 brain.js mediaRulesBlock 同语义 (只发清单内文件、
  //   只在明确索要时发、标记单独占一行原样照抄)。⚠ 三处模板改动必须同步 (铁律: 模板两边一致)。
  if (Array.isArray(t.media) && t.media.length && channel === "qywx") {
    const ex = t.media[0];
    sys += "\n\n[可发送资料库, 客户索要资料时按需发送, 只允许发送下面列出的文件]:\n" +
      t.media.map((m) => "- " + m.filename + (m.kb_q ? ": " + m.kb_q : "") + " → [SEND_FILE:" + m.filename + "]").join("\n") +
      "\n[发送判定 — 每条客户消息都必须先过这一步, 与回复长短无关]:\n" +
      "第一步: 客户有没有开口要资料? 算「要」的: 提到资料名/文件名 (如\"报价单\"), 或说\"发我一份\"\"发个XX\"\"把XX发来\"\"给我一份\"。\n" +
      "不算「要」的: 只是问价格、问产品、问功能、闲聊 → 只用文字回复, 绝不追加任何标记 (防骚扰铁律, 不能违反)。\n" +
      "第二步: 判定=「要」→ 回复末尾必须追加对应标记: 先换行, 标记单独占一行, 把清单里那个方括号串原样照抄 (一字不改)。\n" +
      "只说\"好嘞这就发你\"却不带标记 = 任务失败 = 骗客户, 绝不允许。标记是回复的一部分, 不是可选项。\n" +
      "判定只看上面清单的文件名: 客户要的与任一文件名相同或明显指同一份 → 直接发, 不要反问, 不要被知识库内容带偏。\n" +
      "客户要的资料清单里没有 → 回复: 目前没有这份资料, 我让人补上。不追加标记, 绝不编造文件名。\n" +
      "示例: 客户说\"把" + ex.filename + "发我一份\" → 你的回复形如 (第一行说法可以自然变化, 第二行标记必须原样照抄):\n好嘞 这就发你\n[SEND_FILE:" + ex.filename + "]";
    log(`MEDIA_HINT ${t.code} n=${t.media.length}`);
  }
  const messages = [{ role: "system", content: sys }].concat(s.msgs);
  const t0 = Date.now();
  try {
    const r = await httpPostJson(AI_CHAT_URL, { Authorization: "Bearer " + INTERNAL_TOKEN }, { user_id: t.user_id, openid, messages, max_tokens: 220, temperature: 0.7 }, AI_DEADLINE_MS);
    const cost = Date.now() - t0;
    let j = {}; try { j = JSON.parse(r.body); } catch {}
    if (r.status === 200 && j.success && j.content) {
      // 素材标记: 从回复剥离 [SEND_FILE:xxx] → 文字发完后再发文件 (剥离后的文字进会话记忆,
      //   否则模型下轮会看到自己的标记并模仿成"文字里的乱码")。
      const parsed = splitMediaRefs(j.content, t.media);
      if (parsed.stripped !== j.content) log(`MEDIA_REF ${t.code} n=${parsed.refs.length} ${parsed.refs.map((x) => x.filename).join(",")}`);
      log(`AI_OK uid=${t.user_id} cost=${cost}ms len=${parsed.stripped.length}`);
      pushMsg(s, "assistant", parsed.stripped);
      const resp = { reply: parsed.stripped, quota_token: j.quota_token || null };
      if (parsed.refs.length) resp.mediaRefs = parsed.refs;
      return resp;
    }
    s.msgs.pop(); // 失败轮不进记忆
    if (r.status === 402 && j.error === "license_expired") return { reply: t.cfg.expired_reply };
    if (r.status === 429 && /quota_/.test(String(j.error))) return { reply: t.cfg.quota_reply };
    log(`AI_FAIL uid=${t.user_id} http=${r.status} cost=${cost}ms err=${String(j.error || "").slice(0, 80)}`);
    return null;
  } catch (e) {
    log(`AI_ERR uid=${t.user_id} cost=${Date.now() - t0}ms ${(e.name + ":" + e.message).slice(0, 120)}`);
    s.msgs.pop();
    return null;
  }
}

// 素材标记提取 + 白名单校验 (2026-10-01; 对应桌面端 ai.rs extract_media_refs / 云端 brain.js
//   extractAndValidateMedia)。安全铁律: 只在**清单内的文件名**才允许发 —— 模型幻觉出的文件名
//   一律剥掉标记不发送 (防把不存在/越权的文件发出去)。剥离后的文本才是给客户看的正文。
function splitMediaRefs(raw, media) {
  const allow = new Map((media || []).map((m) => [m.filename, m]));
  const refs = [];
  const stripped = String(raw || "").replace(/\[SEND_FILE:([^\]\n]+)\]/g, (_all, name) => {
    const key = String(name).trim();
    const hit = allow.get(key);
    if (hit && refs.every((r) => r.filename !== hit.filename)) refs.push(hit);
    return "";
  }).replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
  return { stripped: stripped || String(raw || "").trim(), refs };
}

// 微信客服媒体消息 (2026-10-01): 上传临时素材 (media/upload, 3 天有效) → send_msg image/file。
//   素材内容从 auth /internal/gzh/media/:id 现取 (快照只带元数据); media_id 按 tenant+id+md5 缓存,
//   避免每条消息重复上传 (企微上传有频次限制)。任何失败只记日志 —— 文字回复已送达, 不能因附件砸掉主链。
const qyMediaCache = new Map();  // tenantCode|mediaId|md5 → {media_id, ts}
async function qyFetchMedia(t, mediaId) {
  const r = await httpGetJson(AUTH_URL + "/internal/gzh/media/" + encodeURIComponent(mediaId), { Authorization: "Bearer " + INTERNAL_TOKEN }, 6000);
  if (r.status !== 200) throw new Error("media_fetch_" + r.status);
  const j = JSON.parse(r.body);
  if (!j.success || !j.content_b64) throw new Error("media_fetch_bad");
  return j;
}
async function qyUploadMedia(t, item) {
  // item: {id, filename, kind, md5?} 内容现取
  const m = await qyFetchMedia(t, item.id);
  const buf = Buffer.from(m.content_b64, "base64");
  const md5 = crypto.createHash("md5").update(buf).digest("hex");
  const ck = t.code + "|" + item.id + "|" + md5;
  const c = qyMediaCache.get(ck);
  if (c && Date.now() - c.ts < 2 * 24 * 3600 * 1000) return c.media_id;  // 官方 3 天有效, 留 1 天安全边
  const type = item.kind === "image" ? "image" : "file";
  const media_id = await qyUploadBuf(t, buf, m.filename, type);
  qyMediaCache.set(ck, { media_id, ts: Date.now() });
  return media_id;
}
async function qyUploadBuf(t, buf, filename, type) { // multipart 上传核心 (内容已是字节; 素材库/人工二维码共用)
  const boundary = "----WAI" + crypto.randomBytes(12).toString("hex");
  const head = Buffer.from(
    "--" + boundary + "\r\n" +
    'Content-Disposition: form-data; name="media"; filename="' + String(filename).replace(/"/g, "") + '"\r\n' +
    "Content-Type: application/octet-stream\r\n\r\n");
  const tail = Buffer.from("\r\n--" + boundary + "--\r\n");
  const body = Buffer.concat([head, buf, tail]);
  const token = await qyAccessToken(t, false);
  const res = await new Promise((resolve, reject) => {
    const u = new URL(QYAPI_ORIGIN + "/cgi-bin/media/upload?access_token=" + encodeURIComponent(token) + "&type=" + type);
    const lib = u.protocol === "https:" ? https : http;
    const req = lib.request(
      { hostname: u.hostname, port: u.port || (u.protocol === "https:" ? 443 : 80), path: u.pathname + u.search, method: "POST",
        headers: { "Content-Type": "multipart/form-data; boundary=" + boundary, "Content-Length": body.length },
        timeout: 20000 },
      (rs) => { let b = ""; rs.on("data", (c2) => (b += c2)); rs.on("end", () => resolve({ status: rs.statusCode, body: b })); });
    req.on("error", reject);
    req.on("timeout", () => req.destroy(new Error("qy_media_upload_timeout")));
    req.end(body);
  });
  let j = {}; try { j = JSON.parse(res.body); } catch {}
  if (res.status !== 200 || j.errcode !== 0 || !j.media_id) throw new Error("media_upload_fail_" + res.status + "_" + (j.errcode ?? "?"));
  return j.media_id;
}
// 人工二维码 (2026-10-02 老板实令「人工必发微信二维码」, 与 gzh humanReply/kefu_picurl 对齐):
//   kefu_picurl 外链现下现传, media_id 复用 qyMediaCache (键=tenant|kefu|md5); 失败不砸主链 (话术已送达)。
function httpGetBin(url, timeoutMs) {
  return new Promise((resolve, reject) => {
    const u = new URL(url);
    const lib = u.protocol === "https:" ? https : http;
    const req = lib.get(u, { timeout: timeoutMs || 8000, headers: { "User-Agent": "Mozilla/5.0" } }, (rs) => {
      if (rs.statusCode !== 200) { rs.resume(); return reject(new Error("pic_get_" + rs.statusCode)); }
      const chunks = [];
      rs.on("data", (c) => chunks.push(c));
      rs.on("end", () => resolve(Buffer.concat(chunks)));
    });
    req.on("error", reject);
    req.on("timeout", () => req.destroy(new Error("pic_get_timeout")));
  });
}
async function qySendKefuPic(t, touser, openKfId) {
  const url = String(t.cfg.kefu_picurl || "");
  if (!url) return;
  try {
    const buf = await httpGetBin(url);
    const md5 = crypto.createHash("md5").update(buf).digest("hex");
    const ck = t.code + "|kefu|" + md5;
    let media_id;
    const c = qyMediaCache.get(ck);
    if (c && Date.now() - c.ts < 2 * 24 * 3600 * 1000) media_id = c.media_id;
    else {
      media_id = await qyUploadBuf(t, buf, "kefu_qr.png", "image");
      qyMediaCache.set(ck, { media_id, ts: Date.now() });
    }
    const j = await qyApiPost(t, "send_msg", { touser, open_kfid: openKfId, msgtype: "image", image: { media_id } });
    if (j.errcode === 0) log(`[qy] KEFU_PIC_OK → ${touser.slice(0, 6)}***`);
    else log(`[qy] KEFU_PIC_FAIL errcode=${j.errcode} ${String(j.errmsg || "").slice(0, 60)}`);
  } catch (e) {
    log(`[qy] KEFU_PIC_ERR ${String(e.message).slice(0, 100)}`);
  }
}
async function qySendMedia(t, touser, openKfId, refs) {
  for (const item of refs) {
    try {
      const media_id = await qyUploadMedia(t, item);
      const msgtype = item.kind === "image" ? "image" : "file";
      const payload = msgtype === "image" ? { media_id } : { media_id };
      const j = await qyApiPost(t, "send_msg", { touser, open_kfid: openKfId, msgtype, [msgtype]: payload });
      if (j.errcode === 0) log(`[qy] MEDIA_OK ${msgtype} ${item.filename} → ${touser.slice(0, 6)}***`);
      else log(`[qy] MEDIA_FAIL ${msgtype} ${item.filename} errcode=${j.errcode} ${String(j.errmsg || "").slice(0, 60)}`);
    } catch (e) {
      log(`[qy] MEDIA_ERR ${item.filename}: ${String(e.message).slice(0, 100)}`);  // 文字已送达, 附件失败不砸主链
    }
  }
}

// 送达退款: 被动回复拿不到微信送达回执——回写帧在 end 完成前被掐(5s 超时断连)=「扣了条没回复」, 退还那次消费。// ai 台账一次性+60s TTL, 重复退只会 refunded:false, 桥端无需记账。
// 两种掐连形态都要盖住(T11 血案): ①AI 已回、end 半途断 → close 监听+!writableFinished
// ②AI 还在路上连接就断(close 先于 token 存在发生, 事后挂监听收不到) → 入口注册 alive 旗, AI 回来时判旗。
function doRefund(quotaToken, why) {
  log("DELIVERY_MISS(" + why + ") → refund " + String(quotaToken).slice(0, 8));
  httpPostJson(AI_ORIGIN + "/api/gzh/refund", { Authorization: "Bearer " + INTERNAL_TOKEN }, { quota_token: quotaToken }, 1500)
    .then((r) => log("REFUND_RESP " + String(r.body).slice(0, 80)))
    .catch((e) => log("REFUND_ERR " + String(e.message).slice(0, 80)));
}
function finishReply(res, alive, quotaToken, xml) {
  if (quotaToken && !alive) { doRefund(quotaToken, "pre-end"); } // 连接早已断, 写了也没人收
  else if (quotaToken) {
    res.on("close", () => { if (!res.writableFinished) doRefund(quotaToken, "mid-write"); });
  }
  try { res.end(xml); } catch {}
}

const seen = new Map();
function seenDup(id) {
  const now = Date.now();
  for (const [k, v] of seen) if (now - v > 15 * 60 * 1000) seen.delete(k);
  if (seen.has(id)) return true;
  seen.set(id, now);
  return false;
}

function loopback(req) {
  const ra = (req.socket && req.socket.remoteAddress) || "";
  return ra === "127.0.0.1" || ra === "::1" || ra === "::ffff:127.0.0.1";
}
function bearerOk(req) {
  if (!loopback(req)) return false;
  if (!INTERNAL_TOKEN) return false;
  const auth = (req.headers.authorization || "").replace(/^Bearer\s+/i, "").trim();
  return auth === INTERNAL_TOKEN;
}

// ── v5.9.50 企微 kf: 游标持久化 / access_token / qyapi 出站 / 事件消费 ──────────
let qyState = {}; // key=tenantCode+"|"+openKfId → cursor(重启丢cursor=重放历史, 必须落盘)
try { qyState = JSON.parse(fs.readFileSync(QY_STATE_FILE, "utf8")) || {}; } catch {}
let qySaveTimer = null;
function qyStateSave() { // debounce 2s 合并写; 失败仅日志(下轮事件仍带旧cursor, msgid排重兜底)
  if (qySaveTimer) return;
  qySaveTimer = setTimeout(() => {
    qySaveTimer = null;
    try { fs.writeFileSync(QY_STATE_FILE, JSON.stringify(qyState)); } catch (e) { log("[qy] STATE_FAIL " + String(e.message).slice(0, 80)); }
  }, 2000);
  qySaveTimer.unref();
}
const qySeen = new Map(); // code → Set(msgid) 每租户500, 插入序淘汰(≈LRU): 防企微重试/多路 sync 重烧 AI
function qyDup(code, msgid) {
  let s = qySeen.get(code);
  if (!s) { s = new Set(); qySeen.set(code, s); }
  if (s.has(msgid)) return true;
  s.add(msgid);
  if (s.size > 500) s.delete(s.values().next().value);
  return false;
}
const qyMedia = new Map(); // code|external_userid → ts: 非文字消息引导语每会话10分钟只发一次
function qyMediaOnce(key) {
  const now = Date.now();
  for (const [k, v] of qyMedia) if (now - v > 10 * 60 * 1000) qyMedia.delete(k);
  if (qyMedia.has(key)) return true;
  qyMedia.set(key, now);
  return false;
}
const qyTokens = new Map(); // code → {token, ts}; auth 侧本就缓存, 桥 100s 只防抖
async function qyAccessToken(t, fresh) {
  const c = qyTokens.get(t.code);
  if (!fresh && c && Date.now() - c.ts < 100 * 1000) return c.token;
  const r = await httpGetJson(AUTH_URL + "/internal/gzh/qy_token?code=" + encodeURIComponent(t.code) + (fresh ? "&fresh=1" : ""), { Authorization: "Bearer " + INTERNAL_TOKEN }, 3000);
  let j = {}; try { j = JSON.parse(r.body); } catch {}
  if (r.status !== 200 || !j.success || !j.access_token) throw new Error("qy_token_fail_" + r.status);
  qyTokens.set(t.code, { token: j.access_token, ts: Date.now() });
  return j.access_token;
}
function qyHttpJson(urlStr, payload, timeoutMs) { // qyapi 出站=核心 https(官方域); selftest 注入 http:// 同源走 http
  return new Promise((resolve, reject) => {
    const u = new URL(urlStr);
    const lib = u.protocol === "https:" ? https : http;
    const data = JSON.stringify(payload);
    const req = lib.request(
      { hostname: u.hostname, port: u.port || (u.protocol === "https:" ? 443 : 80), path: u.pathname + u.search, method: "POST",
        headers: { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(data) }, timeout: timeoutMs },
      (res) => { let body = ""; res.on("data", (c) => (body += c)); res.on("end", () => resolve({ status: res.statusCode, body })); }
    );
    req.on("error", reject);
    req.on("timeout", () => req.destroy(new Error("qy_http_timeout")));
    req.end(data);
  });
}
async function qyApiPost(t, api, payload) {
  for (let i = 0; i < 2; i++) { // 40001/42001=token 失效 → auth 强刷(fresh=1)只重试一次, 防抖动打转
    const token = await qyAccessToken(t, i === 1);
    const r = await qyHttpJson(QYAPI_ORIGIN + "/cgi-bin/kf/" + api + "?access_token=" + encodeURIComponent(token), payload, QY_TIMEOUT_MS);
    let j = {}; try { j = JSON.parse(r.body); } catch {}
    if (r.status !== 200) throw new Error("qy_" + api + "_http_" + r.status);
    if ((j.errcode === 40001 || j.errcode === 42001) && i === 0) { log("[qy] TOK_STALE " + api + " → fresh"); continue; }
    if (j.errcode !== 0) log(`[qy] API_FAIL ${api} t=${t.code} errcode=${j.errcode} ${String(j.errmsg || "").slice(0, 60)}`);
    return j;
  }
  return { errcode: -1 };
}
async function qyReply(t, touser, openKfId, content) {
  return qyApiPost(t, "send_msg", { touser, open_kfid: openKfId, msgtype: "text", text: { content: String(content).slice(0, 600) } });
}

// ── v5.9.54 客户联系营销 (客户群发/客户朋友圈): 独立于 kf 的 externalcontact 出站 ──
// 官方红线: 群发/朋友圈都是「API 建任务 → 员工企微 App 确认」半自动, 每客户每月 4 条 (腾讯防骚扰, 不可绕)。
const qyExtTokens = { token: "", ts: 0 }; // 客户联系 token 全企业一份 (非按租户)
async function qyExternalToken(fresh) {
  if (!fresh && qyExtTokens.token && Date.now() - qyExtTokens.ts < 100 * 1000) return qyExtTokens.token;
  const r = await httpGetJson(AUTH_URL + "/internal/gzh/qy_external_token" + (fresh ? "?fresh=1" : ""), { Authorization: "Bearer " + INTERNAL_TOKEN }, 3000);
  let j = {}; try { j = JSON.parse(r.body); } catch {}
  if (r.status !== 200 || !j.success || !j.access_token) throw new Error("qy_ext_token_fail_" + r.status);
  qyExtTokens.token = j.access_token; qyExtTokens.ts = Date.now();
  return j.access_token;
}
async function qyExtApiPost(api, payload) { // 40001/42001 强刷重试一次, 与 qyApiPost 同构
  for (let i = 0; i < 2; i++) {
    const token = await qyExternalToken(i === 1);
    const r = await qyHttpJson(QYAPI_ORIGIN + "/cgi-bin/externalcontact/" + api + "?access_token=" + encodeURIComponent(token), payload, QY_TIMEOUT_MS);
    let j = {}; try { j = JSON.parse(r.body); } catch {}
    if (r.status !== 200) throw new Error("qyext_" + api + "_http_" + r.status);
    if ((j.errcode === 40001 || j.errcode === 42001) && i === 0) { log("[qyext] TOK_STALE " + api + " → fresh"); continue; }
    if (j.errcode !== 0) log(`[qyext] API_FAIL ${api} errcode=${j.errcode} ${String(j.errmsg || "").slice(0, 60)}`);
    return j;
  }
  return { errcode: -1 };
}
function mktSender(t) { return String((t.cfg && t.cfg.moment_sender) || "").trim(); }
async function qyMomentCreate(t, text) { // 朋友圈发表任务 (text≤4000B 官方限, 600 收敛)
  const sender = mktSender(t);
  if (!sender) throw new Error("moment_sender_missing");
  return qyExtApiPost("add_moment_task", { visible_range: { sender_list: { user_list: [sender] } }, text: { content: String(text).slice(0, 600) } }); // 官方形(95094, 2025/09版): sender_list 是对象 {user_list:["userid"...]} —— 10/4 真枪 40058 两次实锤(数组/对象数组都不对)
}
async function qyGroupMsgCreate(t, text, extUserids) { // 客户群发任务; external_userid 省略=sender 全部客户(官方语义)
  const sender = mktSender(t);
  if (!sender) throw new Error("moment_sender_missing");
  const body = { chat_type: "single", sender, text: { content: String(text).slice(0, 600) } };
  if (Array.isArray(extUserids) && extUserids.length) body.external_userid = extUserids.map(String).slice(0, 10000);
  return qyExtApiPost("add_msg_template", body);
}
// 定时朋友圈: 租户 cfg moment_enabled=1 + moment_texts[] + moment_sender + moment_wday(0=周日..6=周六, -1=每天) + moment_hour(0-23)。
// 每自然日每租户最多建 1 次 (marker 落 qyState, 与 kf 游标同盘); 文案按调用序轮换。
let momentSeq = 0;
async function momentTick(now) {
  const d = now || new Date();
  const today = d.toISOString().slice(0, 10);
  for (const t of snap.byCode.values()) {
    if (t.kind !== "qywx") continue;
    const c = t.cfg || {};
    if (Number(c.moment_enabled) !== 1) continue;
    const texts = Array.isArray(c.moment_texts) ? c.moment_texts.filter((x) => typeof x === "string" && x.trim()) : [];
    if (!texts.length) continue;
    const sender = String(c.moment_sender || "").trim();
    if (!sender) continue;
    const wday = Number.isFinite(Number(c.moment_wday)) ? Number(c.moment_wday) : 1;
    const hour = Math.min(Math.max((c.moment_hour | 0) || 10, 0), 23);
    if (d.getHours() !== hour) continue;
    if (wday >= 0 && d.getDay() !== wday) continue;
    const mkey = "moment|" + t.code;
    if (qyState[mkey] === today) continue;
    const text = texts[momentSeq++ % texts.length].trim();
    qyState[mkey] = today; qyStateSave(); // 先占位后建任务: tick 间是异步边界, 后写会让并发 tick 重复建 (自测 Q15f 实锤)
    try {
      const j = await qyMomentCreate(t, text);
      if (j.errcode !== 0) delete qyState[mkey]; // 失败回滚: 下一 tick 重试 (持续故障=每 tick 一试, 不放大)
      else log("[mkt] MOMENT_TASK t=" + t.code + " jobid=" + String(j.jobid || "").slice(0, 24));
    } catch (e) { delete qyState[mkey]; log("[mkt] MOMENT_ERR t=" + t.code + " " + String(e.message).slice(0, 80)); }
  }
}
const MOMENT_TICK_MS = parseInt(process.env.GZH_MOMENT_TICK_MS || "60000", 10);
if (MOMENT_TICK_MS > 0) setInterval(() => { momentTick().catch(() => {}); }, MOMENT_TICK_MS).unref(); // 0=关(多实例部署时副实例必须置 0, 防重复建任务)

const qySyncBusy = new Set(); // skey 在途锁: 企微重推/连续事件并发双拉同一游标, 先到者消费后到者 95011 (10/3 真枪实锤)
async function handleKfEvent(t, evToken, openKfId) {
  const skey = (t.code || t.original_id) + "|" + openKfId;
  if (qySyncBusy.has(skey)) { log("[qy] SYNC_BUSY t=" + t.code + " 在途丢弃(在途轮会拉全量, 事件只当触发器)"); return; }
  qySyncBusy.add(skey);
  try {
    let cold = !qyState[skey]; // 冷启动(无持久游标): 只认5分钟内新消息, 忽略企微重放的陈旧历史
    const nowSec = Math.floor(Date.now() / 1000);
    let cursor = qyState[skey] || "";
    for (let round = 0; round < 10 && cursor !== "END"; round++) { // "END" 哨兵=某轮没拿到 next_cursor, 防固定游标空转
      const body = { token: evToken, limit: 1000, open_kfid: openKfId };
      if (cursor) body.cursor = cursor;
      const j = await qyApiPost(t, "sync_msg", body);
      if (j.errcode === 95011 && cursor) { // 官方客服后台网页在线/并发双拉会烧掉游标(10/3 真枪实锤: 烧后无自愈=通道死) → 弃游标从窗口头重拉
        log("[qy] CURSOR_BURNT t=" + t.code + " 弃游标重拉(冷闸5分钟新鲜度+msgid排重防重放)");
        delete qyState[skey]; qyStateSave();
        cold = true; cursor = "";
        continue;
      }
      if (j.errcode !== 0) { log("[qy] SYNC_FAIL t=" + t.code + " errcode=" + j.errcode); return; }
      const msgs = j.msg_list || [];
      for (const m of msgs) await qyHandleMsg(t, m, openKfId, cold && (m.send_time | 0) < nowSec - 300);
      if (msgs.length) log(`[qy] SYNC t=${t.code} n=${msgs.length} more=${j.has_more ? 1 : 0}`);
      cursor = j.next_cursor || "END";
      if (j.next_cursor) { qyState[skey] = cursor; qyStateSave(); } // 每批落游标, 崩溃少重放
      if (!j.has_more) break;
    }
  } finally { qySyncBusy.delete(skey); }
}
function qyKfDataIngress(t, dec, tag, res) { // v5.9.56 suite/tpl 数据回调共用落点: 先 ACK success 再异步拉消息 (与直连 /qy/callback 同纪律)
  const ev = pick(dec.plainXml, "Event") || "";
  const kfId = pick(dec.plainXml, "OpenKfId") || "";
  const evToken = pick(dec.plainXml, "Token") || "";
  log(`[${tag}] CB t=${t.code} ev=${ev} kf=${kfId}`);
  res.end("success");
  if (ev === "kf_msg_or_event" && evToken && kfId) handleKfEvent(t, evToken, kfId).catch((e) => log(`[${tag}] EVT_ERR ` + String(e.message).slice(0, 120)));
}
async function qyHandleMsg(t, m, openKfId, stale) {
  const user = String(m.external_userid || "");
  if (m.msgid && qyDup(t.code, m.msgid)) return;
  if (stale) { log("[qy] STALE_SKIP t=" + t.code + " id=" + m.msgid); return; }
  if (m.msgtype === "event") {
    const ev = (m.event && m.event.eventtype) || "";
    if (ev === "enter_session" && m.event.welcome_code && t.cfg.subscribe_text) {
      const j = await qyApiPost(t, "send_msg_on_event", { code: m.event.welcome_code, msgtype: "text", text: { content: String(t.cfg.subscribe_text).slice(0, 600) } });
      if (j.errcode === 0) log("[qy] WELCOME t=" + t.code + " user=" + user.slice(0, 6) + "***");
    }
    return;
  }
  if (m.origin !== 3) return; // 3=客户消息; 系统/接待员消息一律不接
  if (m.msgtype !== "text") {
    if (qyMediaOnce(t.code + "|" + user)) return;
    await qyReply(t, user, openKfId, "请直接用文字描述您的问题~");
    return;
  }
  const content = String((m.text && m.text.content) || "").slice(0, 500);
  if (!content) return;
  log("[qy] TEXT t=" + t.code + " " + user.slice(0, 6) + "***: " + content.slice(0, 60));
  if (t.cfg.human_keys.some((k) => content.includes(k))) { // 人工不走 AI 不烧额度(与 gzh 路同铁律)
    const hr = t.cfg.human_reply || (t.cfg.kefu_picurl ? "长按识别二维码，加客服微信直接聊～" : "正在为您转接人工客服，请稍候。");
    await qyReply(t, user, openKfId, hr);
    await qySendKefuPic(t, user, openKfId); // 10/2 老板实令: 人工必发微信二维码 (与 gzh humanReply 对齐)
    return;
  }
  if (rlHit(t.code)) { log("[qy] RL_HIT " + t.code); await qyReply(t, user, openKfId, localAnswer(t, content) || t.cfg.default_fallback); return; }
  const r = await askAI(t, user, content, "qywx"); // 复用现链: KB渠道闸+行业包+会话记忆+过期/额度话术
  const answer = (r && r.reply) || localAnswer(t, content) || t.cfg.default_fallback;
  let j;
  try { j = await qyReply(t, user, openKfId, answer); }
  catch (e) { if (r && r.quota_token) doRefund(r.quota_token, "qy_send_err"); log("[qy] SEND_ERR " + String(e.message).slice(0, 80)); return; }
  if (j.errcode === 0) log(`[qy] SEND_OK t=${t.code} user=${user.slice(0, 6)}*** len=${String(answer).length}`);
  else if (r && r.quota_token) doRefund(r.quota_token, "qy_send_" + j.errcode); // 扣量没送到=与 gzh 送达退款同判据
  // 文字送达后再发附件 (2026-10-01): 只有文字成功才发, 失败不重试 (客户已收到说明文字, 附件丢了比骚扰轻)
  if (j.errcode === 0 && r && Array.isArray(r.mediaRefs) && r.mediaRefs.length) {
    await qySendMedia(t, user, openKfId, r.mediaRefs);
  }
}

const server = http.createServer(async (req, res) => {
  const u = new URL(req.url, "http://gzh");
  const path = u.pathname;
  if (path === "/health") { res.setHeader("Content-Type", "application/json"); res.end(JSON.stringify({ ok: true, snap_version: snap.version, tenants: snap.count, packs: packCache.size, uptime: process.uptime() })); return; }
  if (path === "/internal/invalidate") { // 发布即生效: auth publish 后打这里, 桥立即重拉
    if (!bearerOk(req)) { res.statusCode = 401; res.end(); return; }
    snap.ts = 0; fetchSnapshot(); res.end("{\"ok\":true}"); return;
  }
  if (path === "/internal/qy/moment" || path === "/internal/qy/groupmsg") { // v5.9.54 营销手动口 (控制台/curl; Bearer+loopback)
    if (req.method !== "POST") { res.statusCode = 405; res.end(); return; }
    if (!bearerOk(req)) { res.statusCode = 401; res.end(); return; }
    let b = "";
    req.on("data", (c) => { b += c; if (b.length > 50000) { res.statusCode = 413; res.end(); req.destroy(); } });
    req.on("end", async () => {
      let j = {}; try { j = JSON.parse(b || "{}"); } catch {}
      const t = snap.byCode.get(String(j.code || ""));
      const text = String(j.text || "").trim();
      if (!t || t.kind !== "qywx" || !text) { res.statusCode = 400; res.setHeader("Content-Type", "application/json"); res.end(JSON.stringify({ success: false, error: "bad_code_or_text" })); return; }
      const isMoment = path === "/internal/qy/moment";
      try {
        const r = isMoment ? await qyMomentCreate(t, text) : await qyGroupMsgCreate(t, text, j.external_userid);
        res.setHeader("Content-Type", "application/json");
        res.end(JSON.stringify({ success: r.errcode === 0, errcode: r.errcode, errmsg: r.errmsg, jobid: r.jobid || "", msgid: r.msgid || "", fail_list: r.fail_list || [] }));
        if (r.errcode === 0) { // moment 手动成功也吃掉当日定时位 (同一天不重复建任务); groupmsg 仅留操作记录
          qyState[(isMoment ? "moment" : "groupmsg") + "|" + t.code] = new Date().toISOString().slice(0, 10); qyStateSave();
        }
      } catch (e) {
        res.statusCode = 502; res.setHeader("Content-Type", "application/json");
        res.end(JSON.stringify({ success: false, error: String(e.message).slice(0, 100) }));
      }
    });
    return;
  }
  let code = null; // v5.9.50: qy 通道与公众号同形, nginx 剥前缀转发 /qy/callback[/:code]
  const isSuiteCmd = path === "/qy/suite"; // v5.9.53 suite 指令回调 (票据+授权事件)
  const isSuiteData = path === "/qy/suite/data"; // v5.9.53 suite 数据回调 (授权企业 kf 消息)
  const isTpl = path === "/qy/tpl"; // v5.9.53 代开发模板回调 (票据+授权事件, 单 URL)
  const isTplData = path === "/qy/tpl/data"; // v5.9.56 tpl 数据回调专用路 (模板数据回调URL; 企微若与指令共用 /qy/tpl 也在那侧分流)
  const isQy = !isSuiteCmd && !isSuiteData && !isTpl && !isTplData && (path === "/qy/callback" || path.startsWith("/qy/callback/"));
  if (isTpl || isTplData) {
    if (!TPL_ON) { res.statusCode = 404; res.end(); return; }
  } else if (isSuiteCmd || isSuiteData) {
    if (!SUITE_ON) { res.statusCode = 404; res.end(); return; } // suite 未配置 = 路由不存在
  } else {
    const prefix = isQy ? "/qy/callback" : "/callback";
    if (path === prefix) code = null;
    else if (path.startsWith(prefix + "/")) code = decodeURIComponent(path.slice((prefix + "/").length));
    else { res.statusCode = 404; res.end(); return; }
  }

  if (req.method === "GET") { // 接入验证: GET 不带租户信息, 只能靠 path code; legacy /callback=自营
    const q = u.searchParams;
    if (isTpl || isTplData) { // v5.9.53/56 代开发模板回调配置验证: tpl 级 Token/AESKey 解 echostr
      const qq = { msg_signature: q.get("msg_signature"), timestamp: q.get("timestamp"), nonce: q.get("nonce"), echostr: q.get("echostr") };
      const r = qyc.verifyGetAny(TPL_TOKEN, TPL_AESKEY, qq);
      if (!r) { log("[tpl] CHECK_FAIL"); res.statusCode = 403; res.end("forbidden"); return; }
      log("[tpl] CHECK_PASS rid=" + String(r.receiveid).slice(0, 12));
      res.end(r.plain); return;
    }
    if (isSuiteCmd || isSuiteData) { // v5.9.53 suite 回调配置保存验证: suite 级 Token/AESKey 解 echostr
      const qq = { msg_signature: q.get("msg_signature"), timestamp: q.get("timestamp"), nonce: q.get("nonce"), echostr: q.get("echostr") };
      const r = qyc.verifyGetAny(SUITE_TOKEN, SUITE_AESKEY, qq);
      if (!r) { log("[suite] CHECK_FAIL " + (isSuiteCmd ? "cmd" : "data")); res.statusCode = 403; res.end("forbidden"); return; }
      if (isSuiteCmd && SUITE_ID && r.receiveid !== SUITE_ID && r.receiveid !== SUITE_PROVIDER_CORPID) {
        log("[suite] CHECK_RID_REJECT cmd rid=" + String(r.receiveid).slice(0, 12)); // 形态存疑只记前12位
        res.statusCode = 403; res.end("forbidden"); return;
      }
      log("[suite] CHECK_PASS " + (isSuiteCmd ? "cmd" : "data") + " rid=" + String(r.receiveid).slice(0, 12)); // 真枪确认 receiveid 形态后再收紧
      res.end(r.plain); return;
    }
    if (isQy) { // 企微: echostr=base64密文 → 验签解密对 corpid → 原样回明文(纯文本, 无引号无BOM)
      const t = code ? snap.byCode.get(code) : null;
      const qq = { msg_signature: q.get("msg_signature"), timestamp: q.get("timestamp"), nonce: q.get("nonce"), echostr: q.get("echostr") };
      if (t && t.kind === "qywx" && t.aes_key && String(t.original_id || "").startsWith(QY_PENDING_PREFIX)) {
        // v5.9.51 pending 路: corpid 未知 → verifyGetAny 解出 receiveid 过格式闸 → auth /internal/gzh/qy_bind 回填 → 回显明文。
        // auth 非200/网络失败 → 403 且不回显(企微侧显示校验失败=正确语义); 日志只带状态码, 不打凭据。
        const r = qyc.verifyGetAny(t.msg_token, t.aes_key, qq);
        if (!r || !QY_CORPID_RE.test(r.receiveid)) { log("[qy] BIND_REJECT code=" + code); res.statusCode = 403; res.end("forbidden"); return; }
        try {
          const br = await httpPostJson(AUTH_URL + "/internal/gzh/qy_bind", { Authorization: "Bearer " + INTERNAL_TOKEN }, { code, corpid: r.receiveid }, 3000);
          let bj = {}; try { bj = JSON.parse(br.body); } catch {}
          if (br.status === 200 && bj.success) {
            log("[qy] BIND_PASS " + code + " → " + r.receiveid.slice(0, 8) + "***");
            res.end(r.plain); return;
          }
          log("[qy] BIND_FAIL " + code + " http=" + br.status);
        } catch (e) {
          log("[qy] BIND_ERR " + code + " " + String(e.message).slice(0, 80));
        }
        res.statusCode = 403; res.end("forbidden"); return;
      }
      const plain = t && t.kind === "qywx" && t.aes_key
        ? qyc.verifyGet(t.msg_token, t.aes_key, t.original_id, qq)
        : null;
      if (plain == null) { log("[qy] CHECK_FAIL code=" + (code || "-")); res.statusCode = 403; res.end("forbidden"); return; }
      log("[qy] CHECK_PASS " + t.code); res.end(plain); return;
    }
    const t = code ? snap.byCode.get(code) : findTenant(SELF_ORIGINAL_ID, null);
    if (!t || t.kind === "qywx") { log("CHECK_NO_TENANT code=" + (code || "self")); res.statusCode = 403; res.end("forbidden"); return; }
    if (checkSig(t.msg_token, q.get("signature"), q.get("timestamp"), q.get("nonce"))) {
      log("CHECK_PASS " + (code || "self"));
      res.end(q.get("echostr") || "");
    } else { log("CHECK_FAIL " + (code || "self")); res.statusCode = 403; res.end("forbidden"); }
    return;
  }
  if (req.method !== "POST") { res.statusCode = 405; res.end(); return; }
  const q = u.searchParams;
  let body = "";
  req.on("data", (c) => { body += c; if (body.length > 200000) { res.statusCode = 413; res.end(); req.destroy(); } });
  req.on("end", async () => {
    let alive = true; // 断连旗必须在 askAI 之前挂(close 可能早于 token 存在, 见 finishReply 注释)
    res.on("close", () => { alive = false; });
    try {
      if (isTpl || isSuiteCmd) { // v5.9.53 指令回调 (suite/tpl 同构, 密钥与 source 不同): 解密转 auth /internal/gzh/suite_event
        const tk = isTpl ? TPL_TOKEN : SUITE_TOKEN;
        const ak = isTpl ? TPL_AESKEY : SUITE_AESKEY;
        const tag = isTpl ? "tpl" : "suite";
        const qq = { msg_signature: q.get("msg_signature"), timestamp: q.get("timestamp"), nonce: q.get("nonce") };
        const dec = qyc.decryptPostAny(tk, ak, qq, body);
        if (!dec) { log("[" + tag + "] CMD_SIG_FAIL"); res.statusCode = 403; res.end("forbidden"); return; }
        if (!isTpl && SUITE_ID && !suiteRidOk(dec.receiveid)) {
          log("[suite] CMD_RID_REJECT rid=" + String(dec.receiveid).slice(0, 12));
          res.statusCode = 403; res.end("forbidden"); return;
        }
        const it = pick(dec.plainXml, "InfoType") || "";
        if (isTpl && !it) { // v5.9.56: tpl 数据回调与指令共用 URL 时, 无 InfoType=应用消息/事件 → 按授权企业 corpid 路由进 kf 链
          const toD = pick(dec.plainXml, "ToUserName") || pick(body, "ToUserName") || "";
          const td = findTenant(toD, null);
          if (!td || td.kind !== "qywx" || td.auth_mode !== "tpl") { log("[tpl] DATA_NO_TENANT to=" + String(toD).slice(0, 10)); res.statusCode = 403; res.end("forbidden"); return; }
          if (String(dec.receiveid || "") !== String(td.original_id)) { log("[tpl] DATA_RID_REJECT t=" + td.code); res.statusCode = 403; res.end("forbidden"); return; }
          qyKfDataIngress(td, dec, "tpl", res);
          return;
        }
        if (it === "create_auth" || it === "reset_permanent_code" || it === "change_auth" || it === "cancel_auth") {
          // 10/2 调试: 测试授权事件字段形态与正式不同 (AuthCorpId 400), 只记标签名不记值 (数据纪律)
          log("[" + tag + "] EVT_KEYS " + (dec.plainXml.match(/<(\w+)>/g) || []).join(","));
        }
        const fwd = {
          source: isTpl ? "tpl" : "suite",
          info_type: it,
          ticket: pick(dec.plainXml, "SuiteTicket") || "",
          auth_corpid: pick(dec.plainXml, "AuthCorpId") || "",
          outer_to: pick(body, "ToUserName") || "", // 10/2 测试授权事件内层字段形态存疑 → 外层明文字段一并转给 auth 兜底
          auth_code: pick(dec.plainXml, "AuthCode") || "",
          state: pick(dec.plainXml, "State") || "",
        };
        log("[" + tag + "] CMD " + (it || "-") + (fwd.auth_corpid ? " corpid=" + fwd.auth_corpid.slice(0, 8) + "***" : ""));
        try {
          const r = await httpPostJson(AUTH_URL + "/internal/gzh/suite_event", { Authorization: "Bearer " + INTERNAL_TOKEN }, fwd, 9000);
          if (r.status >= 200 && r.status < 300) res.end("success");
          else { log("[" + tag + "] CMD_FWD_" + r.status + " " + String(r.body).slice(0, 120)); res.statusCode = 502; res.end("retry"); }
        } catch (e) { log("[" + tag + "] CMD_FWD_ERR " + String(e.message).slice(0, 80)); res.statusCode = 502; res.end("retry"); }
        return;
      }
      if (isTplData) { // v5.9.56 tpl 数据回调专用路: 外层 ToUserName=授权企业corpid → tpl 租户 → tpl 级 key 解密 → kf 链
        const to = pick(body, "ToUserName") || "";
        const t = findTenant(to, null);
        if (!t || t.kind !== "qywx" || t.auth_mode !== "tpl") { log("[tpl] DATA_NO_TENANT to=" + String(to).slice(0, 10)); res.statusCode = 403; res.end("forbidden"); return; }
        const dec = qyc.decryptPost(TPL_TOKEN, TPL_AESKEY, t.original_id, { msg_signature: q.get("msg_signature"), timestamp: q.get("timestamp"), nonce: q.get("nonce") }, body);
        if (!dec) { log("[tpl] DATA_SIG_FAIL " + t.code); res.statusCode = 403; res.end("forbidden"); return; }
        qyKfDataIngress(t, dec, "tpl", res);
        return;
      }
      if (isSuiteData) { // v5.9.53 数据回调: 外层 ToUserName=授权corpid → suite 模式租户 → suite key 解密 → 复用 kf 链
        const to = pick(body, "ToUserName") || "";
        const t = findTenant(to, null);
        if (!t || t.kind !== "qywx" || t.auth_mode !== "suite") { log("[suite] DATA_NO_TENANT to=" + to.slice(0, 10)); res.statusCode = 403; res.end("forbidden"); return; }
        const dec = qyc.decryptPost(SUITE_TOKEN, SUITE_AESKEY, t.original_id, { msg_signature: q.get("msg_signature"), timestamp: q.get("timestamp"), nonce: q.get("nonce") }, body);
        if (!dec) { log("[suite] DATA_SIG_FAIL " + t.code); res.statusCode = 403; res.end("forbidden"); return; }
        qyKfDataIngress(t, dec, "suite", res);
        return;
      }
      if (isQy) { // v5.9.50 企微 kf 推送: 验签解密 → 永远先回 success 再异步(连续10分钟不响应=配置被标异常)
        const to = pick(body, "ToUserName") || ""; // 外层明文自带 corpid, 租户权威同 gzh 路
        const t = findTenant(to, code);
        if (!t || t.kind !== "qywx") { log("[qy] NO_TENANT to=" + to + " code=" + (code || "-")); res.statusCode = 403; res.end("forbidden"); return; }
        if (String(t.original_id || "").startsWith(QY_PENDING_PREFIX)) { log("[qy] CB_PENDING " + t.code); res.statusCode = 403; res.end("forbidden"); return; } // pending=无 secret 干不了活, 只服务 GET 校验(契约§状态语义/§4.3; 日志名按任务书 CB_PENDING)
        const dec = qyc.decryptPost(t.msg_token, t.aes_key, t.original_id, { msg_signature: q.get("msg_signature"), timestamp: q.get("timestamp"), nonce: q.get("nonce") }, body);
        if (!dec) { log("[qy] SIG_FAIL " + t.code); res.statusCode = 403; res.end("forbidden"); return; }
        const ev = pick(dec.plainXml, "Event") || "";
        const kfId = pick(dec.plainXml, "OpenKfId") || "";
        const evToken = pick(dec.plainXml, "Token") || "";
        log(`[qy] CB t=${t.code} ev=${ev} kf=${kfId}`);
        res.end("success");
        if (ev === "kf_msg_or_event" && evToken && kfId) handleKfEvent(t, evToken, kfId).catch((e) => log("[qy] EVT_ERR " + String(e.message).slice(0, 120)));
        return;
      }
      const msgType = pick(body, "MsgType");
      const msgId = pick(body, "MsgId") || "";
      const from = pick(body, "FromUserName") || "";
      const to = pick(body, "ToUserName") || "";
      const fromMask = from.slice(0, 6) + "***";
      // 租户权威=ToUserName(推送原文自带); path code 只作降级提示
      const t = findTenant(to, code);
      if (!t) { log("UNKNOWN_TENANT to=" + to + " code=" + (code || "-")); res.statusCode = 403; res.end("forbidden"); return; }
      if (t.kind === "qywx") { log("CROSS_KIND gzh<-qywx " + t.code); res.statusCode = 403; res.end("forbidden"); return; } // 防串道
      if (!checkSig(t.msg_token, q.get("signature"), q.get("timestamp"), q.get("nonce"))) { log("POST_SIG_FAIL " + t.code); res.statusCode = 403; res.end("forbidden"); return; }
      const dupKey = (t.code || to) + "|" + msgId;
      if (msgId && seenDup(dupKey)) { log("DUP " + dupKey); res.end(""); return; } // 微信 3 次重试→第 2/3 次空串不处理
      log(`MSG t=${t.code} type=${msgType} id=${msgId} from=${fromMask}`);
      const c = t.cfg;
      if (msgType === "text" || msgType === "voice") {
        const content = msgType === "voice" ? (pick(body, "Recognition") || "").slice(0, 500) : (pick(body, "Content") || "").slice(0, 500);
        if (msgType === "voice" && !content) return res.end(textReply(from, to, "没听清呢，麻烦用文字再说一下～"));
        log((msgType === "voice" ? "VOICE " : "TEXT ") + t.code + " " + fromMask + ": " + content.slice(0, 60));
        if (c.human_keys.some((k) => content.includes(k))) return res.end(humanReply(t, from, to)); // 人工不走 AI 不烧额度
        if (rlHit(t.code)) { log("RL_HIT " + t.code); return res.end(textReply(from, to, localAnswer(t, content) || c.default_fallback)); }
        const r = content ? await askAI(t, from, content) : null;
        const answer = (r && r.reply) || localAnswer(t, content) || c.default_fallback;
        return finishReply(res, alive, r && r.quota_token, textReply(from, to, answer));
      } else if (msgType === "event") {
        const ev = pick(body, "Event") || "";
        log("EVENT " + t.code + " " + ev + " from=" + fromMask);
        if (ev === "subscribe") res.end(textReply(from, to, c.subscribe_text));
        else res.end("");
      } else if (msgType === "image") {
        res.end(textReply(from, to, c.image_note));
      } else { res.end(""); }
    } catch (e) { log("ERR " + String(e.message).slice(0, 150)); try { res.end(""); } catch {} }
  });
});

if (!INTERNAL_TOKEN) { console.error("[gzh] GZH_INTERNAL_TOKEN missing"); process.exit(1); }
server.listen(PORT, "127.0.0.1", () => { log(`START P3 port=${PORT} auth=${AUTH_URL} ai=${AI_CHAT_URL}`); fetchSnapshot(); });
