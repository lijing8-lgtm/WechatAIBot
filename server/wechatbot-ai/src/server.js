// wechatbot-ai/server.js - 微客 AI 助手 真实 AI 代理 (老板 2026-09-01 拍板)
//   6 DashScope key 池 (老板桌面 C:\Users\Administrator\Desktop\微客AI阿里key.txt)
//   + cooldown 30s + 多模态 qwen3.8-flash (OpenAI 兼容)
//   替换 shaicheck-backend 透传 + 旧 GLM key 池
//
// 端点:
//   POST /api/ai/chat  - 桌面端 → wechatbot-ai → dashscope qwen3.8-flash → 响应
//   GET  /health       - 健康检查 (含 6 key 池状态)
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
  const now = Date.now();
  const keyInfo = keyPool.keys.map((k) => ({
    id: k.id,
    active: k.cooldownUntil <= now,
    cooldown_remaining_ms: Math.max(0, k.cooldownUntil - now),
    failures: k.failures,
  }));
  res.json({
    status: "ok",
    service: "wechatbot-ai",
    mode: "qwen3.7-flash-direct",
    model: UPSTREAM_MODEL,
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

// A40: embedding 路由 — text-embedding-v3 (512 维) 通过 OpenAI 兼容端点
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
    if (![512, 768, 1024, 1536].includes(dimension)) {
      return res.status(400).json({ success: false, error: "dimension 必须是 512/768/1024/1536" });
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
        model: "text-embedding-v3",
        input: arr,
        encoding_format: "float",
      };
      if (dimension !== 1536) body.dimensions = dimension;  // v3 默认 1024, 可改 512/768/1024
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
          return res.json({ success: true, model: "text-embedding-v3", dimension, vectors, usage: r.data.usage || null });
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
        ? "今日已达上限, 明日 0 点自动刷新"
        : "本月额度已用完, 升级套餐或下月 1 号自动刷新",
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
