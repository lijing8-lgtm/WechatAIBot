// wechatbot-ai/server.js - 微客 AI 助手 真实 AI 代理 (老板 2026-09-01 拍板)
//   6 DashScope key 池 (老板桌面 C:\Users\Administrator\Desktop\微客AI阿里key.txt)
//   + cooldown 30s + 多模态 qwen3.8-flash (OpenAI 兼容)
//   替换 shaicheck-backend 透传 + 旧 GLM key 池
//
// 端点:
//   POST /api/ai/chat  - 桌面端 → wechatbot-ai → dashscope qwen3.8-flash → 响应
//   GET  /health          - 健康检查 (精简版, 不泄露 key 池信息)
//   GET  /internal/health - 完整 key 池状态 (环回 + INTERNAL_TOKEN, 运维用)
//
// 老板铁令: AI key 必须由服务端持有, wechatbot-ai 持 key, 客户端零 key
require("dotenv").config();
// A38 应修6: DashScope key 加密存储
//   .env 只放 DASHSCOPE_KEYS_CIPHER (openssl aes-256-cbc -pbkdf2) + DASHSCOPE_KEY_PASS
//   启动时解密还原成 process.env.DASHSCOPE_KEYS, 旧版 .env 的明文 DASHSCOPE_KEYS 仍兼容
if (process.env.DASHSCOPE_KEYS_CIPHER && process.env.DASHSCOPE_KEY_PASS) {
  try {
    const cp = require("child_process");
    const decrypted = cp.execSync(
      `echo "${process.env.DASHSCOPE_KEYS_CIPHER}" | base64 -d | openssl enc -aes-256-cbc -d -pbkdf2 -pass "pass:${process.env.DASHSCOPE_KEY_PASS}"`,
      { encoding: "utf8", shell: "/bin/bash" }
    ).trim();
    process.env.DASHSCOPE_KEYS = decrypted;
    console.log(`[INIT] DASHSCOPE_KEYS decrypted (${decrypted.split(',').length} keys, cipher mode)`);
  } catch (e) {
    console.error("[INIT] DASHSCOPE_KEYS decrypt FAIL:", e.message);
    process.exit(1);  // 启动失败, 不允许用空 keys 启动
  }
}



const express = require("express");
const axios = require("axios");
const jwt = require("jsonwebtoken");
const quota = require('./quota');
const crypto = require("crypto");

const PORT = parseInt(process.env.PORT || "6000");
const JWT_SECRET = process.env.JWT_SECRET; if (!JWT_SECRET) throw new Error("JWT_SECRET env required (发布安全: 不再提供默认值)");
const UPSTREAM_BASE = process.env.UPSTREAM_BASE || "https://dashscope.aliyuncs.com/compatible-mode/v1";
const UPSTREAM_CHAT_PATH = process.env.UPSTREAM_CHAT_PATH || "/chat/completions";
// A31(老板 9/4 拍板): 全线切 qwen3.7-flash (0.2元/M 多模态, 实测关思考后回复 1.0s/提取 8.9s/图片直读 2.9s)
//   注意 .env 里的 UPSTREAM_MODEL / UPSTREAM_TIMEOUT_MS 会覆盖这里的默认值, 两处要一起改
const UPSTREAM_MODEL = process.env.UPSTREAM_MODEL || "qwen3.7-flash";
const UPSTREAM_TIMEOUT_MS = parseInt(process.env.UPSTREAM_TIMEOUT_MS || "60000");
const KEY_COOLDOWN_MS = parseInt(process.env.KEY_COOLDOWN_MS || "30000");

// 解析 6 DashScope key (逗号分隔)
const DASHSCOPE_KEYS = (process.env.DASHSCOPE_KEYS || "").split(",")
  .map((s) => s.trim())
  .filter(Boolean);

// Key 池 (轮询 + cooldown)
const keyPool = {
  keys: DASHSCOPE_KEYS.map((k, i) => ({
    id: i,
    key: k,
    cooldownUntil: 0,
    failures: 0,
  })),
  pickNext: function () {
    const now = Date.now();
    const available = this.keys.filter((k) => k.cooldownUntil <= now);
    if (available.length === 0) return null;
    // 简单轮询: 选 failures 最少的 (sticky 失败避免)
    available.sort((a, b) => a.failures - b.failures);
    return available[0];
  },
  markSuccess: function (id) {
    const k = this.keys.find((k) => k.id === id);
    if (k) {
      k.cooldownUntil = 0;
      k.failures = 0;
    }
  },
  markFailed: function (id, status) {
    const k = this.keys.find((k) => k.id === id);
    if (!k) return;
    k.failures += 1;
    // 401/429/5xx → cooldown 30s
    if (status === 401 || status === 429 || status >= 500) {
      k.cooldownUntil = Date.now() + KEY_COOLDOWN_MS;
      console.log(
        `[KEY] key#${id} cooldown ${KEY_COOLDOWN_MS / 1000}s (status=${status})`
      );
    }
  },
};

console.log(
  `[INIT] wechatbot-ai qwen-pool loaded: ${keyPool.keys.length} keys, model=${UPSTREAM_MODEL}`
);

// ========================================================================
// 通用响应
// ========================================================================
const ok = (data, message = "ok") => ({ code: 0, message, data });
const err = (code, message, status = 200) => ({ code, message, status });

// JWT 中间件
function authMiddleware(req, res, next) {
  const auth = req.headers.authorization || "";
  const token = auth.replace(/^Bearer\s+/i, "").trim();
  if (!token) return res.status(401).json(err(401, "未登录"));
  try {
    req.user = jwt.verify(token, JWT_SECRET);
    next();
  } catch (e) {
    return res.status(401).json(err(401, "令牌无效或已过期: " + e.message));
  }
}

// ========================================================================
// 调 dashscope qwen3.7-flash (6 key 池轮询 + cooldown, A31 起关思考)
// ========================================================================
async function callUpstreamAI(messages, options = {}) {
  if (keyPool.keys.length === 0) {
    throw new Error("DASHSCOPE_KEYS empty");
  }
  const maxRetries = Math.min(3, keyPool.keys.length);
  let lastErr = null;
  for (let i = 0; i < maxRetries; i++) {
    const k = keyPool.pickNext();
    if (!k) {
      throw new Error(
        `all keys cooling down (cooldown ${KEY_COOLDOWN_MS / 1000}s)`
      );
    }
    const url = `${UPSTREAM_BASE}${UPSTREAM_CHAT_PATH}`;
    const body = {
      model: options.model || UPSTREAM_MODEL,
      messages,
    };
    if (options.max_tokens) body.max_tokens = options.max_tokens;
    if (options.temperature !== undefined) body.temperature = options.temperature;
    // A31(9/4 实测): qwen3.7-flash 默认开思考, 571/630 输出 token 是 reasoning,
    //   回复 6.5~12.9s / 提取 56.9s; 关掉后回复 1.0s / 提取 8.9s, 质量不降
    body.enable_thinking = false;

    try {
      const r = await axios.post(url, body, {
        headers: {
          "Content-Type": "application/json",
          Authorization: `Bearer ${k.key}`,
        },
        timeout: UPSTREAM_TIMEOUT_MS,
        validateStatus: () => true, // 不抛错, 自己处理
      });
      if (r.status >= 200 && r.status < 300) {
        keyPool.markSuccess(k.id);
        return r.data;
      }
      const preview =
        typeof r.data === "string" ? r.data.slice(0, 200) : JSON.stringify(r.data).slice(0, 200);
      lastErr = `status=${r.status} body=${preview}`;
      console.warn(`[QWEN] key#${k.id} failed: ${lastErr}, trying next`);
      keyPool.markFailed(k.id, r.status);
      // 401/403 永久失效, 直接退出
      if (r.status === 401 || r.status === 403) {
        throw new Error(`key#${k.id} permanently failed: ${lastErr}`);
      }
    } catch (e) {
      lastErr = e.message;
      console.warn(`[QWEN] key#${k.id} exception: ${e.message}`);
      // A31(9/4): 超时=模型慢或上游堵, 换 key 没用, 白烧 60s×3 还拖死客户端 → 立即失败
      if (e.code === "ECONNABORTED" || /timeout/i.test(e.message)) {
        throw new Error(`upstream_timeout: ${e.message}`);
      }
      keyPool.markFailed(k.id, 0);
    }
  }
  throw new Error(`all_keys_failed: ${lastErr}`);
}

// ========================================================================
// 路由
// ========================================================================
const app = express();

// A38 发布安全: 每 user 每分钟 N 次请求 (防单 JWT 洪水调用)
const _rlBuckets = new Map(); // userId -> {count, resetAt}
const RL_PER_MIN = parseInt(process.env.RATE_LIMIT_PER_MIN || "30");
function rateLimit(req, res, next) {
  if (!req.user || !req.user.user_id) return next();
  const uid = req.user.user_id;
  const now = Date.now();
  let b = _rlBuckets.get(uid);
  if (!b || now > b.resetAt) {
    b = { count: 0, resetAt: now + 60000 };
    _rlBuckets.set(uid, b);
  }
  b.count += 1;
  if (b.count > RL_PER_MIN) {
    return res.status(429).json({ success: false, error: "rate_limit", message: "请求过快, 请 60s 后重试", retry_after_ms: b.resetAt - now });
  }
  next();
}

app.use(express.json({ limit: "4mb" })); // image_url base64 可能较大

// CORS

// A38: user plan/active 60s 内存缓存, 避免每请求查 auth 服务
const _userCache = new Map(); // userId -> {plan, active, cachedAt}
const AUTH_URL = process.env.AUTH_URL || 'http://127.0.0.1:4460';
async function getUserPlanActive(userId, token) {
  const now = Date.now();
  const cached = _userCache.get(userId);
  if (cached && now - cached.cachedAt < 60000) return cached;
  try {
    // 用调用方的 JWT 调 auth /api/auth/verify 拿 active/plan (需要同一个 JWT_SECRET)
    const r = await axios.get(`${AUTH_URL}/api/auth/verify`,
    
      { headers: { Authorization: `Bearer ${token}` }, timeout: 5000, validateStatus: () => true });
    if (r.status >= 200 && r.status < 300 && r.data && r.data.data) {
      const acct = r.data.data.account || {};
      const entry = { plan: acct.plan || 'std', active: acct.active !== false, cachedAt: now };
      _userCache.set(userId, entry);
      return entry;
    }
  } catch (e) {
    console.warn('[QUOTA] getUserPlanActive FAIL:', e.message);
  }
  // 兜底: 不阻塞请求, 视为 std 活跃
  const fallback = { plan: 'std', active: true, cachedAt: now };
  _userCache.set(userId, fallback);
  return fallback;
}

app.use((req, res, next) => {
  // A38 发布安全: CORS 白名单 (禁止 *, 仅放 dingdang.asia + 本地 desktop origin)
const ALLOWED_ORIGINS = new Set(["https://dingdang.asia", "http://dingdang.asia", "tauri://localhost", "https://tauri.localhost"]);
const reqOrigin = req.headers.origin || "";
if (ALLOWED_ORIGINS.has(reqOrigin)) {
  res.setHeader("Access-Control-Allow-Origin", reqOrigin);
  res.setHeader("Vary", "Origin");
} else {
  res.setHeader("Access-Control-Allow-Origin", "https://dingdang.asia");
}
res.setHeader("Access-Control-Allow-Credentials", "true");
  res.setHeader("Access-Control-Allow-Methods", "POST,GET,OPTIONS");
  res.setHeader("Access-Control-Allow-Headers", "Content-Type,Authorization");
  if (req.method === "OPTIONS") {
    res.writeHead(200);
    return res.end();
  }
  next();
});

// 健康检查
app.get("/health", (req, res) => {
  // 安全审计 P2-2 (9/8): /health 公开响应不再泄露 key 池容量指纹;
  // 完整 key 池状态移至 /internal/health (环回 + INTERNAL_TOKEN)
  res.json({
    status: "ok",
    service: "wechatbot-ai",
    model: UPSTREAM_MODEL,
    uptime: process.uptime(),
    time: new Date().toISOString(),
  });
});

// POST /api/ai/chat
//   请求: {message: {messages, model?, max_tokens?, temperature?}}
//   响应: OpenAI 兼容 {success, choices:[{message:{content, role}, index, finish_reason}], model, content}

// A38: quota 状态查询 (前端仪表盘用, 不消耗)
app.get("/api/ai/quota", authMiddleware, async (req, res) => {
  const userId = req.user.user_id;
  const token = req.headers.authorization.replace(/^Bearer\s+/i, '');
  const planActive = await getUserPlanActive(userId, token);
  const info = quota.peek(userId, planActive.plan, planActive.active);
  res.json({ success: true, user_id: userId, plan: planActive.plan, active: planActive.active, ...info });
});

// A40(9/4): text-embedding-v3 (512 维). 老板 9/5 拍板 v5.5.5-poc3 切换 qwen3.7-text-embedding-flash (0.063 元/百万向量, 比 v4 多语言+AIRBench-zh 提升)
//   复用 DashScope keyPool 6 keys + cooldown 30s + JWT 鉴权
//   老板拍板: 双路并行取高分 (关键词 + embedding), 0.0007 元/千 token
app.post("/api/embed", authMiddleware, rateLimit, async (req, res) => {
  try {
    const texts = (req.body || {}).texts || (req.body || {}).text;
    if (!texts || (Array.isArray(texts) && texts.length === 0)) {
      return res.status(400).json({ success: false, error: "texts/text 必填" });
    }
    const arr = Array.isArray(texts) ? texts : [texts];
    if (arr.some(t => typeof t !== "string" || t.length === 0 || t.length > 2048)) {
      return res.status(400).json({ success: false, error: "texts 每个 1-2048 字" });
    }
    const dimension = parseInt((req.body || {}).dimension || "512");
    if (![512, 768, 1024].includes(dimension)) {
      return res.status(400).json({ success: false, error: "dimension 必须是 512/768/1024 (qwen3.7-text-embedding-flash max 1024)" });
    }

    // 复用 callUpstreamAI 那套 keyPool + cooldown, 改写成 embedding
    if (keyPool.keys.length === 0) {
      throw new Error("DASHSCOPE_KEYS empty");
    }
    const maxRetries = Math.min(3, keyPool.keys.length);
    let lastErr = null;
    for (let i = 0; i < maxRetries; i++) {
      const k = keyPool.pickNext();
      if (!k) throw new Error("all_keys_cooling_down");
      const url = `${UPSTREAM_BASE.replace("/compatible-mode/v1", "")}/compatible-mode/v1/embeddings`;
      const body = {
        model: "qwen3.7-text-embedding-flash",
        input: arr,
        encoding_format: "float",
      };
      if (dimension !== 1024) body.dimensions = dimension;  // qwen3.7-text-embedding-flash 默认 1024, 可改 512/768/1024
      try {
        const r = await axios.post(url, body, {
          headers: { "Content-Type": "application/json", Authorization: `Bearer ${k.key}` },
          timeout: UPSTREAM_TIMEOUT_MS,
          validateStatus: () => true,
        });
        if (r.status >= 200 && r.status < 300 && r.data?.data) {
          keyPool.markSuccess(k.id);
          // 按输入顺序返回向量
          const vectors = r.data.data.map(d => d.embedding);
          return res.json({ success: true, model: "qwen3.7-text-embedding-flash", dimension, vectors, usage: r.data.usage || null });
        }
        lastErr = `status=${r.status} body=${JSON.stringify(r.data).slice(0, 200)}`;
        keyPool.markFailed(k.id, r.status);
        if (r.status === 401 || r.status === 403) {
          throw new Error(`embed_key#${k.id} permanently failed`);
        }
      } catch (e) {
        lastErr = e.message;
        keyPool.markFailed(k.id, 0);
        if (e.code === "ECONNABORTED" || /timeout/i.test(e.message)) {
          throw new Error(`embed_timeout: ${e.message}`);
        }
      }
    }
    throw new Error(`all_keys_failed: ${lastErr}`);
  } catch (e) {
    console.error("[EMBED] ERROR:", e.message);
    res.status(503).json({ success: false, error: e.message });
  }
});

// ========================================================================
// 物流查询 (快递100) — POST /api/express/query
//   场景: 客户在微信里发来快递运单号 → 桌面端提取单号 → 调本端点 → 快递100 → 轨迹回给 AI 组织回复话术
//   客户端零 key: KUAIDI100_KEY / KUAIDI100_CUSTOMER 只在云端 .env, 客户端只认本端点
//
//   官方接口出处 (2026-09-08 核实):
//     1) 单号识别 GET  http://www.kuaidi100.com/autonumber/auto?num=<单号>&key=<key>
//     2) 实时查询 POST https://poll.kuaidi100.com/poll/query.do
//        官方文档 https://api.kuaidi100.com/document/5f0ffb5ebc8da837cbd8aefc.html
//
//   签名 (文档 1.3 / 错误码 503):
//     sign = MD5(param + key + customer), 拼接顺序 param→key→customer, 中间无分隔符, 结果转 32 位大写
//
//   计费口径 (官方):
//     · 同一运单号 40 天内多次查询不重复扣费 → 轨迹查询可以放心查
//     · 单号识别接口是另算的 → 识别结果进程内缓存 24h, 避免重复烧钱
//     · 官方另有提醒: "请控制每一单查询频率至少在半小时以上, 否则会造成锁单" (文档开头)
//
//   硬红线: key / customer / sign 绝不落日志、绝不进返回体; 日志里的单号一律掩码 (保留前 4 后 4)
// ========================================================================
const KD100_POLL_URL = "https://poll.kuaidi100.com/poll/query.do";
const KD100_AUTONUM_URL = "http://www.kuaidi100.com/autonumber/auto";
const KD100_TIMEOUT_MS = 8000;                          // 8s 超时, 不能拖死微信回复
const KD100_COMPANY_CACHE_TTL_MS = 24 * 60 * 60 * 1000; // 单号识别结果缓存 24h
const KD100_TRACE_LIMIT = 8;                            // traces 只留最近 8 条, 防 prompt 过长

// 单号识别结果缓存: 单号 -> {com, name, cachedAt}
const _kdCompanyCache = new Map();

// 常见快递公司编码 -> 中文名 (实时查询接口不返回公司名, 只有走识别才有; 这里做兜底)
const KD100_COM_NAMES = {
  yuantong: "圆通速递", yunda: "韵达快递", shentong: "申通快递", zhongtong: "中通快递",
  shunfeng: "顺丰速运", ems: "EMS", jd: "京东物流", huitongkuaidi: "百世快递",
  debangkuaidi: "德邦快递", youshuwuliu: "优速快递", zhaijisong: "宅急送",
  tiantian: "天天快递", guotongkuaidi: "国通快递", annengwuliu: "安能快运",
  suning: "苏宁物流", youzhengguonei: "邮政快递包裹", kuaijiesudi: "快捷速递",
};

// state 枚举 (官方文档 1.6 基础物流状态, 原样照抄):
//   0在途 1揽收 2疑难 3签收 4退签 5派件 6退回 7转投 8清关
//   10待清关 11清关中 12已清关 13清关异常 14拒签
const KD100_STATE_TEXT = {
  "0": "在途", "1": "揽收", "2": "疑难", "3": "签收", "4": "退签",
  "5": "派件", "6": "退回", "7": "转投", "8": "清关", "10": "待清关",
  "11": "清关中", "12": "已清关", "13": "清关异常", "14": "拒签",
};

// 单号掩码 (日志红线): 保留前 4 后 4, 中间打 *
function maskNumber(n) {
  const s = String(n || "");
  if (s.length <= 8) return s.slice(0, 2) + "***" + s.slice(-2);
  return s.slice(0, 4) + "*".repeat(Math.min(s.length - 8, 12)) + s.slice(-4);
}

// ---- 每日配额闸 (老板 9/8 铁令: "避免过度利用, 费用高涨") ----
//   快递100 是按次计费的 (0.025 元/次, 注册赠送额度有限), 必须防单个账号刷爆。
//   注意: 同一单号 40 天内不重复扣费, 所以真正烧钱的是"大量不同单号",
//   因此闸门按 user_id + 自然日计数 (不按单号, 单号级节流在客户端做 30 分钟防锁单)。
const KD100_DAILY_LIMIT = parseInt(process.env.KUAIDI100_DAILY_LIMIT || "20", 10); // 默认 20 次/天/账号
const _kdDaily = new Map(); // userId -> { day: "YYYY-MM-DD", count: n }

function kdDailyTake(userId) {
  const day = new Date().toISOString().slice(0, 10); // UTC 日切, 与 quota.js 口径一致
  const cur = _kdDaily.get(userId);
  if (!cur || cur.day !== day) {
    if (_kdDaily.size > 20000) _kdDaily.clear(); // 防无界增长
    _kdDaily.set(userId, { day, count: 1 });
    return { ok: true, used: 1, limit: KD100_DAILY_LIMIT };
  }
  if (cur.count >= KD100_DAILY_LIMIT) {
    return { ok: false, used: cur.count, limit: KD100_DAILY_LIMIT };
  }
  cur.count += 1;
  return { ok: true, used: cur.count, limit: KD100_DAILY_LIMIT };
}

// 快递100 签名: MD5(param + key + customer) → 32 位大写
function kd100Sign(param, key, customer) {
  return crypto.createHash("md5").update(param + key + customer, "utf8").digest("hex").toUpperCase();
}

// 单号识别: 命中缓存直接返回, 未命中调 autonumber (另计费用, 结果写缓存)
async function kd100AutoNumber(num, key) {
  const cached = _kdCompanyCache.get(num);
  if (cached && Date.now() - cached.cachedAt < KD100_COMPANY_CACHE_TTL_MS) {
    return { com: cached.com, name: cached.name, cached: true };
  }
  const r = await axios.get(KD100_AUTONUM_URL, {
    params: { num, key },
    timeout: KD100_TIMEOUT_MS,
    validateStatus: () => true,
  });
  if (r.status < 200 || r.status >= 300) throw new Error(`autonumber_http_${r.status}`);
  const list = Array.isArray(r.data) ? r.data : [];
  if (!list.length || !list[0] || !list[0].comCode) throw new Error("autonumber_no_match");
  const com = String(list[0].comCode).toLowerCase();
  const name = list[0].name || KD100_COM_NAMES[com] || com;
  if (_kdCompanyCache.size > 2000) _kdCompanyCache.clear(); // 防无界增长
  _kdCompanyCache.set(num, { com, name, cachedAt: Date.now() });
  return { com, name, cached: false };
}

app.post("/api/express/query", authMiddleware, rateLimit, async (req, res) => {
  let maskedNum = "-";
  try {
    const number = (req.body || {}).number;
    const company = (req.body || {}).company;
    const phone = (req.body || {}).phone;

    if (typeof number !== "string" || !number.trim()) {
      return res.status(400).json({ success: false, error: "number 必填" });
    }
    const num = number.trim();
    // 官方口径单号长度 6-32, 这里放宽到 40 容忍 OCR 误带字符
    if (num.length < 6 || num.length > 40) {
      return res.status(400).json({ success: false, error: "number 长度需 6-40" });
    }
    maskedNum = maskNumber(num);
    if (company !== undefined && (typeof company !== "string" || !company.trim())) {
      return res.status(400).json({ success: false, error: "company 必须是非空字符串" });
    }
    if (phone !== undefined && typeof phone !== "string") {
      return res.status(400).json({ success: false, error: "phone 必须是字符串" });
    }

    // 专业版门禁 (老板 9/8 拍板: 快递查询是 pro/unl 专属, std/trial 不带)。
    // 客户端已有一道本地门禁, 这里是纵深防御 —— 防止旧包/改包绕过客户端直接打接口白嫖付费额度。
    // 判档口径与 quota.js 保持一致: plan 含 unl 或 pro 放行, 其余一律拒绝。
    // getUserPlanActive 带 60s 内存缓存, 常态零额外开销; auth 不可达时它兜底 'std' → 拒绝(安全侧)。
    const _tk = (req.headers.authorization || "").replace(/^Bearer\s+/i, "").trim();
    const _pa = await getUserPlanActive(req.user.user_id, _tk);
    const _plan = String(_pa.plan || "std").toLowerCase();
    if (!_plan.includes("unl") && !_plan.includes("pro")) {
      console.warn(`[EXPRESS] plan_gated user=${req.user.user_id} plan=${_plan} num=${maskedNum}`);
      return res.status(403).json({
        success: false,
        error: "express_plan_required",
        message: "物流查询为专业版功能",
      });
    }

    const key = process.env.KUAIDI100_KEY;
    const customer = process.env.KUAIDI100_CUSTOMER;
    if (!key || !customer) {
      // 未开通物流查询: 不发外网请求, 客户端降级为"反问客户要单号"既有话术, 不能因此报错崩掉
      console.warn(`[EXPRESS] not_configured skip num=${maskedNum}`);
      return res.status(503).json({ success: false, error: "express_not_configured", message: "物流查询未开通" });
    }

    // 每日配额闸: 超了就不再发外网请求 (成本控制, 不是错误)
    const q = kdDailyTake(req.user.user_id);
    if (!q.ok) {
      console.warn(`[EXPRESS] quota_exceeded user=${req.user.user_id} num=${maskedNum} used=${q.used}/${q.limit}`);
      return res.status(429).json({
        success: false,
        error: "express_quota_exceeded",
        message: "今日物流查询次数已达上限, 明日 0 点自动刷新",
        quota: { used: q.used, limit: q.limit },
      });
    }

    // 公司编码: 客户端传了就直接用; 没传就**故意留空**, 让快递100 自己判断是哪家。
    // 9/8 真机实测: 单号识别接口(autonumber) 返回 601 不可用 (官方口径: 需正式充值套餐后才开通),
    //   而实时查询时 com 留空, 快递100 会自动识别 (实测申通单号一次命中, 且识别不额外收费)。
    //   → 不再调识别接口: 省钱 + 少一个失败点。公司名在查询成功后用上游返回的 com 映射。
    let com = company ? company.trim().toLowerCase() : "";
    let comName = KD100_COM_NAMES[com] || com;

    // resultv2=4: 开通行政区域解析 + 轨迹带物流状态名称 (给 AI 组织话术用)
    const paramObj = { com, num, resultv2: "4" };
    if (phone && phone.trim()) paramObj.phone = phone.trim(); // 顺丰/中通必填
    const param = JSON.stringify(paramObj);
    const sign = kd100Sign(param, key, customer);

    const r = await axios.post(
      KD100_POLL_URL,
      new URLSearchParams({ customer, sign, param }).toString(), // 官方要求 x-www-form-urlencoded
      {
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        timeout: KD100_TIMEOUT_MS,
        validateStatus: () => true,
      }
    );

    const d = r.data || {};
    // 官方用 HTTP 200 + returnCode=200 表示成功, 业务错误是 {result:false, returnCode, message} (见文档 1.8/1.9)
    const bizFail = d.result === false || (d.returnCode && String(d.returnCode) !== "200");
    if (r.status < 200 || r.status >= 300 || bizFail) {
      const brief = String(d.message || "").slice(0, 80);
      const rc = String(d.returnCode || "");
      // 顺丰/中通等必须带手机号后四位, 缺了会失败 → 给客户端可识别标记,
      // 让 AI 向客户补问尾号 (老板 9/8 拍板 B 方案: 不预先问所有人, 查不到再补问)
      const needPhone = rc === "408" || /手机号|手机尾号|后四位|收件人手机号/.test(brief);
      console.error(`[EXPRESS] upstream FAIL num=${maskedNum} status=${r.status} returnCode=${rc || "-"} needPhone=${needPhone} msg=${brief}`);
      return res.status(502).json({
        success: false,
        error: needPhone ? "need_phone_tail" : "快递100 查询失败",
        return_code: rc,
        message: needPhone ? "该快递需要手机号后四位" : brief || "上游无结果, 请确认单号与快递公司是否正确",
      });
    }

    // 官方: data 为全量倒序 (时间最新的在最前) → 直接取前 8 条即"最近 8 条", 保持官方顺序不反转
    const raw = Array.isArray(d.data) ? d.data : [];
    const traces = raw.slice(0, KD100_TRACE_LIMIT).map((t) => ({
      time: t.ftime || t.time || "",
      desc: String(t.context || "").slice(0, 200),
    }));
    const state = String(d.state === undefined || d.state === null ? "0" : d.state);
    // ischeck: 官方 "0未签收 1已签收", 缺失时按 state=3(签收) 兜底
    const ischeck = String(d.ischeck === undefined || d.ischeck === null ? "" : d.ischeck);
    const signed = ischeck === "1" || (ischeck === "" && state === "3");
    // com 留空自动识别时, 上游会把识别结果放在 d.com → 反填编码与中文名
    if (!com && d.com) {
      com = String(d.com).toLowerCase();
      comName = KD100_COM_NAMES[com] || com;
    }

    console.log(`[EXPRESS] OK user=${req.user.user_id} num=${maskedNum} com=${com} state=${state} traces=${traces.length}`);
    return res.json({
      success: true,
      data: {
        number: num,
        company: com,
        company_name: comName,
        state,
        // 9/8 实测: state 会返回官方 0-14 表之外的细分码 (如 1002=运输中),
        //   查不到映射时不显示"未知"吓人, 用 ischeck 兜底成"已签收/在途"; AI 主要看 traces 说话
        state_text: KD100_STATE_TEXT[state] || (signed ? "已签收" : "在途"),
        signed,
        traces,
      },
    });
  } catch (e) {
    console.error(`[EXPRESS] ERROR: num=${maskedNum} ${e.message}`);
    res.status(502).json({ success: false, error: `物流查询失败: ${String(e.message).slice(0, 120)}` });
  }
});

app.post("/api/ai/chat", authMiddleware, rateLimit, async (req, res) => {
  // A38 发布安全: quota 闸 (按 user_id 月度限额, 与客户端 limits.rs 四档对齐)
  const userId = req.user.user_id;
  // 拿 active/plan: 内存 60s 缓存, 命中即放, 未命中查 auth 服务
  const token = req.headers.authorization.replace(/^Bearer\s+/i, '');
  const planActive = await getUserPlanActive(userId, token);
  const quotaResult = quota.consume(userId, planActive.plan, planActive.active);
  if (!quotaResult.ok) {
    console.warn(`[QUOTA] userId=${userId} REJECT ${quotaResult.reason} (tier=${quotaResult.quota_info.tier} month=${quotaResult.quota_info.month_used}/${quotaResult.quota_info.monthly})`);
    return res.status(429).json({
      success: false,
      error: quotaResult.reason,
      message: quotaResult.reason === 'quota_daily'
        ? "今日回复已达上限, 请明天再试"
        : (quotaResult.quota_info?.tier === '未激活'
            ? "当前套餐未激活或已到期, 续费后即可继续智能回复"
            : "本周额度已用完, 下周自动释放; 升级套餐可立即获得更多额度"),
      quota_info: quotaResult.quota_info,
    });
  }

  try {
    const { message } = req.body || {};
    if (!message || !Array.isArray(message.messages)) {
      return res.status(400).json(err(400, "message.messages 必填"));
    }

    // 透传给 dashscope (messages 含 image_url content array 自动支持多模态)
    const upstream = await callUpstreamAI(message.messages, {
      model: UPSTREAM_MODEL,  // A2(boss 9/2): ignore client model, server decides
      max_tokens: message.max_tokens,
      temperature: message.temperature,
    });

    // dashscope 返回 OpenAI 兼容 {choices:[{message:{content}}]}
    const content =
      upstream?.choices?.[0]?.message?.content?.toString() ||
      upstream?.text ||
      upstream?.content ||
      "";

    const requestedModel = UPSTREAM_MODEL;
    console.log(
      `[WECHATBOT-AI] userId=${req.user.user_id} OK msgs=${message.messages.length} model=${requestedModel} respLen=${content.length}`
    );

    res.json({
      success: true,
      choices: [
        {
          message: { content, role: "assistant" },
          index: 0,
          finish_reason: "stop",
        },
      ],
      model: requestedModel,
      content,
      usage: upstream?.usage || null, // A30-6 客户端 token 计量透传
    });
  } catch (e) {
    console.error(`[WECHATBOT-AI] ERROR: ${e.message}`);
    if (e.message.includes("all_keys_failed") || e.message.includes("cooling down") || e.message.includes("upstream_timeout")) {
      return res.status(503).json({
        success: false,
        error: e.message,
      });
    }
    res.status(502).json({
      success: false,
      error: `上游 dashscope 错误: ${e.message}`,
    });
  }
});

// ========================================================================
// 内部端点 (推荐奖励): wechatbot-auth 注册成功时调用, 给指定 user_ids 的周池加额度
//   与外部接口隔离: 不走 JWT/限流, 改用共享 INTERNAL_TOKEN (Bearer) 鉴权, 仅 127.0.0.1 内网可达
// ========================================================================
const INTERNAL_TOKEN = process.env.INTERNAL_TOKEN || "";

// 安全审计 P2-1 (9/8): 内部端点代码层强制环回, 不再只依赖 ECS 安全组
const LOOPBACK_ADDRS = new Set(["127.0.0.1", "::1", "::ffff:127.0.0.1"]);
function loopbackOnly(req, res) {
  const ra = (req.socket && req.socket.remoteAddress) || "";
  if (!LOOPBACK_ADDRS.has(ra)) {
    res.status(403).json({ success: false, error: "internal endpoint is loopback-only" });
    return false;
  }
  return true;
}

// 内部运维端点: 完整 key 池状态 (环回 + INTERNAL_TOKEN)
app.get("/internal/health", (req, res) => {
  if (!loopbackOnly(req, res)) return;
  if (!INTERNAL_TOKEN) {
    return res.status(503).json({ success: false, error: "INTERNAL_TOKEN not configured" });
  }
  const auth = (req.headers.authorization || "").replace(/^Bearer\s+/i, "").trim();
  if (auth !== INTERNAL_TOKEN) {
    return res.status(401).json({ success: false, error: "unauthorized" });
  }
  const now = Date.now();
  const keyInfo = keyPool.keys.map((k) => ({
    id: k.id,
    active: k.cooldownUntil <= now,
    cooldown_remaining_ms: Math.max(0, k.cooldownUntil - now),
    failures: k.failures,
  }));
  res.json({
    status: "ok",
    mode: "qwen3.7-flash-direct",
    upstream: UPSTREAM_BASE,
    key_pool: {
      total: keyPool.keys.length,
      active: keyInfo.filter((k) => k.active).length,
      keys: keyInfo,
    },
    uptime: process.uptime(),
    time: new Date().toISOString(),
  });
});

app.post("/internal/quota-bonus", (req, res) => {
  if (!loopbackOnly(req, res)) return;
  if (!INTERNAL_TOKEN) {
    return res.status(503).json({ success: false, error: "INTERNAL_TOKEN not configured" });
  }
  const auth = (req.headers.authorization || "").replace(/^Bearer\s+/i, "").trim();
  if (auth !== INTERNAL_TOKEN) {
    return res.status(401).json({ success: false, error: "unauthorized" });
  }
  const { user_ids, amount } = req.body || {};
  if (!Array.isArray(user_ids) || user_ids.length === 0 || !(amount > 0)) {
    return res.status(400).json({ success: false, error: "user_ids[] 与 amount 必填" });
  }
  const results = user_ids.map((uid) => ({ user_id: uid, bonus: quota.addBonus(uid, amount) }));
  console.log(`[INTERNAL] quota-bonus amount=${amount} users=[${user_ids.join(",")}]`);
  res.json({ success: true, results });
});

// 全局错误处理
app.use((err, req, res, next) => {
  console.error("[UNHANDLED]", err);
  res.status(500).json(err(500, err.message || "internal error"));
});

app.listen(PORT, "0.0.0.0", () => {
  console.log(
    `[WECHATBOT-AI] listening on 0.0.0.0:${PORT} (qwen3.7-flash pool: ${keyPool.keys.length} keys)`
  );
});
