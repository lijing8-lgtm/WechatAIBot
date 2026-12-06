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
const fs = require("fs");   // v5.9.35: dsOfficialKey 读 key 文件用（本文件此前未引 fs）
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

// v5.9.25 (老板 9/22 令 "云端你用 glm-5.3-flash 这个模型吧, 我有 codingplan"):
//   GLM 编码套餐专属端点 (OpenAI 兼容)。9/22 实测: 5 把 key 全通; 思考模式默认开,
//   必须 thinking:{type:'disabled'} (否则 reasoning 吃延迟); **带图消息会被 coding 端点
//   忽略且输出错乱 → 看图直答一律路由回 DashScope qwen 池**。解密失败不致命: glmPool 为空
//   = 自动整体回退 qwen 老链路 (100% 必回优先于模型偏好)。
if (process.env.GLM_KEYS_CIPHER && process.env.GLM_KEY_PASS) {
  try {
    const cp = require("child_process");
    const decrypted = cp.execSync(
      `echo "${process.env.GLM_KEYS_CIPHER}" | base64 -d | openssl enc -aes-256-cbc -d -pbkdf2 -pass "pass:${process.env.GLM_KEY_PASS}"`,
      { encoding: "utf8", shell: "/bin/bash" }
    ).trim();
    process.env.GLM_KEYS = decrypted;
    console.log(`[INIT] GLM_KEYS decrypted (${decrypted.split(',').length} keys, cipher mode)`);
  } catch (e) {
    console.error("[INIT] GLM_KEYS decrypt FAIL (回退 qwen 链路):", e.message);
  }
}



const express = require("express");
const axios = require("axios");
const jwt = require("jsonwebtoken");
const quota = require('./quota');
const docParse = require('./doc_parse');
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
// 备胎模型 (老板 9/14 令 "云端接 deepseek v4.1 flash 作为备用"): 主模型 (qwen) 超时/全 key 失败 →
//   用同一把 DashScope key 换 model=deepseek-v4.1-flash 兜底重试一次。
//   9/14 实测: 现有 key 池直接可调 (compatible-mode 模型列表含 deepseek-v4.1-flash,
//   接受 enable_thinking=false, OpenAI 兼容响应), 不需要新 key/新账号。
//   FALLBACK_MODEL="" 可一键关闭; 备胎独立超时预算, 不让客户白等满 60s。
const FALLBACK_MODEL = process.env.FALLBACK_MODEL !== undefined ? process.env.FALLBACK_MODEL : "deepseek-v4.1-flash";
// v5.9.25 GLM coding-plan 通道参数 (见文件头注释)
const GLM_MODEL = process.env.GLM_MODEL || "glm-5.3-flash";
const GLM_BASE = process.env.GLM_BASE || "https://open.bigmodel.cn/api/coding/paas/v4";
// v5.9.25 当晚老板看账单拍板回退: "后台大模型还是要改回qwen3.7-flash, 其他太贵" →
//   glm 不再默认上位, 改由 GLM_PRIMARY=1 显式开启 (key 与通道保留, 想切回改一行 .env 重启即可)。
const GLM_PRIMARY = process.env.GLM_PRIMARY === "1";
// v5.9.34 (老板 11-13 令 "用deepseek flash作为主通道，glm5.3-flash作为兜底"): DS 主通道开关,
//   缺省开。走 DashScope 兼容端点同 key 池 (callFallbackAI 同路径 9/14 实测可用),
//   模型名复用 FALLBACK_MODEL (deepseek 系 flash)。DS_PRIMARY=0 一键回退 glm 主链。
const DS_PRIMARY = process.env.DS_PRIMARY === undefined ? true : process.env.DS_PRIMARY === "1";
// v5.9.35 (老板 11-13 令 "用官方deepseek apikey，就是叮当小宝CS刚接入的那个"): 官方 DeepSeek 主通道。
//   key 从文件读（与 dingdong-server/.deepseek.key 同源复制，600 root，不进 env/代码/git）；
//   端点 https://api.deepseek.com（OpenAI 兼容），模型 deepseek-flash（官方 Vision 指南实测：
//   data URI base64 直吃=生产 APK 图形式零转换；URL 图/文本均 200 实测通过 11-13）。
const DS_OFFICIAL_KEY_FILE = process.env.DS_OFFICIAL_KEY_FILE || "/opt/wechatbot-ai/.deepseek.key";
const DS_OFFICIAL_URL = process.env.DS_OFFICIAL_URL || "https://api.deepseek.com/chat/completions";
const DS_OFFICIAL_MODEL = process.env.DS_OFFICIAL_MODEL || "deepseek-flash";
let _dsKeyCache = { t: 0, key: null };
function dsOfficialKey() {
  const _t = Date.now();
  if (_t - _dsKeyCache.t > 5000) {
    let k = null;
    try { const x = fs.readFileSync(DS_OFFICIAL_KEY_FILE, "utf8").trim(); k = x || null; } catch (e) { k = null; }
    _dsKeyCache = { t: _t, key: k };
  }
  return _dsKeyCache.key;
}

// glm 上位后, DashScope 池 (看图直答 + glm 失败兜底) 钉死用 qwen —— 不能拿 glm 模型名去调 DashScope
const QWEN_MODEL = process.env.QWEN_MODEL || "qwen3.7-flash";
const FALLBACK_TIMEOUT_MS = parseInt(process.env.FALLBACK_TIMEOUT_MS || "20000", 10);
// 请求体上限 (旧码全部无上限: 一条 quota 可以换来任意大的上游账单)
//   注: 客户端 json 提取用 4096 max_tokens, 所以上限必须 >= 4096
const MAX_CHAT_MESSAGES = parseInt(process.env.MAX_CHAT_MESSAGES || "120", 10);
const MAX_CHAT_CHARS = parseInt(process.env.MAX_CHAT_CHARS || "60000", 10);
const MAX_OUTPUT_TOKENS = parseInt(process.env.MAX_OUTPUT_TOKENS || "4096", 10);
// 2026-12-04(老板令"给客户发半截话"): 128→512 — 客户端 ai.rs 同步改 512。
//   ECS 现役本同步回仓: 含 v5.9.34/35 DeepSeek 官方主通道 (老板 11-13 令, 当年只改线上未入仓),
//   本仓此前缺该段 — 推云前必须以 ECS 现役为基底外科改行, 严禁整文件覆盖。
//   history.db 620 条实锤: 历史最长 5 条全部卡 118~120 字 = 128 token 硬截指纹
//   (brain 云脑链 decide 无拆条, 一次出全文顶得更死)。
//   max_tokens 是保险丝不是软引导: 实际输出仍由 STYLE_RULES 压短, 上限抬高
//   不抬输出费 (按实际生成计费)。兜底老客户端 (直连不带 max_tokens 的请求)。
const DEFAULT_MAX_TOKENS = parseInt(process.env.DEFAULT_MAX_TOKENS || "512", 10);
const MAX_EMBED_BATCH = parseInt(process.env.MAX_EMBED_BATCH || "32", 10);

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
  rr: 0, // 轮转游标
  pickNext: function () {
    const now = Date.now();
    const available = this.keys.filter((k) => k.cooldownUntil <= now);
    if (available.length === 0) {
      // 全部冷却中: 旧码返回 null → 请求直接 503, 全体客户(含付费)一起等 30s。
      //   改为挑"最快出冷却"的那把尽力试一次, 拿可用性换一点点冷却纪律。
      const soonest = this.keys.slice().sort((a, b) => a.cooldownUntil - b.cooldownUntil)[0];
      if (soonest) console.warn(`[KEY] 全部冷却中, 兜底使用 key#${soonest.id} (尽力重试)`);
      return soonest || null;
    }
    // 先按失败次数, 再按轮转顺序打散。
    //   旧码只按 failures 排序 → 并发请求全都选到同一个"失败最少"的 key#0, 另外 5 把闲着。
    const L = this.keys.length;
    available.sort((a, b) => {
      if (a.failures !== b.failures) return a.failures - b.failures;
      return ((a.id - this.rr + L) % L) - ((b.id - this.rr + L) % L);
    });
    this.rr = (this.rr + 1) % L;
    return available[0];
  },
  // 永久隔离一把失效的 key (401/403): cooldownUntil=Infinity → pickNext 永远跳过它
  quarantine: function (id, why) {
    const k = this.keys.find((k) => k.id === id);
    if (!k) return;
    k.cooldownUntil = Number.POSITIVE_INFINITY;
    k.failures += 1;
    const alive = this.keys.filter((x) => x.cooldownUntil <= Date.now()).length;
    console.error(`[KEY] key#${id} 永久隔离 (${why}), 剩余可用 ${alive}/${this.keys.length}`);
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
// 空 key 池 = 每个 /api/ai/chat 都会 503。旧码照样启动 (表现为"服务在跑但全都不回复"),
//   与解密失败时的 process.exit(1) 口径一致: 配置错误要立刻暴露, 不要装作健康。
if (keyPool.keys.length === 0) {
  console.error("[FATAL] DASHSCOPE_KEYS 为空 (且无法解密): 所有 AI 请求都会失败, 拒绝启动。请检查 .env 的 DASHSCOPE_KEYS / DASHSCOPE_KEYS_CIPHER。");
  process.exit(1);
}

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
//   v5.8.14 配套: 本函数只管 qwen 池; 对外入口是下方 callUpstreamAI (含 deepseek 备胎兜底)
// ========================================================================
async function callQwenPool(messages, options = {}) {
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
      // 401/403 = 这把 key 失效。旧码直接 throw → **6 把里坏 1 把就整服务不可用**,
      //   明明还有 5 把健康。现在只隔离这一把, 继续试下一把。
      if (r.status === 401 || r.status === 403) {
        keyPool.quarantine(k.id, `status=${r.status}`);
        continue;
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

// 备胎: 同一把 DashScope key, 只换 model (9/14 实测现有 key 可调 deepseek-v4.1-flash)。
//   成功返回上游原始 OpenAI 兼容体 (调用方按 choices[0].message.content 取, 与 qwen 同构);
//   失败/未配置返回 null, 由上层把 qwen 的原始错误抛出 (错误语义与退款逻辑零改动)。
//   注意: 备胎失败**不**进 qwen keyPool 的 cooldown/隔离账 (那是 qwen 的池, 与 deepseek 无关)。
async function callFallbackAI(messages, options, primaryErr) {
  if (!FALLBACK_MODEL) return null;
  const k = keyPool.pickNext();
  if (!k) return null; // 一把 key 都没有 (启动期已拒绝, 理论到不了这里)
  const body = { model: FALLBACK_MODEL, messages };
  if (options.max_tokens) body.max_tokens = options.max_tokens;
  if (options.temperature !== undefined) body.temperature = options.temperature;
  body.enable_thinking = false; // 9/14 实测 deepseek-v4.1-flash 接受该参数 (reasoning_content 返回空)
  try {
    const r = await axios.post(
      `${UPSTREAM_BASE}${UPSTREAM_CHAT_PATH}`,
      body,
      {
        headers: { "Content-Type": "application/json", Authorization: `Bearer ${k.key}` },
        timeout: FALLBACK_TIMEOUT_MS,
        validateStatus: () => true,
      }
    );
    const content = r.data?.choices?.[0]?.message?.content;
    if (r.status >= 200 && r.status < 300 && content) {
      console.warn(
        `[FALLBACK] qwen 失败 (${String(primaryErr).slice(0, 90)}) → ${FALLBACK_MODEL} 救回 OK respLen=${content.length}`
      );
      return r.data;
    }
    console.warn(`[FALLBACK] ${FALLBACK_MODEL} 也未成功 status=${r.status}`);
    return null;
  } catch (e) {
    console.warn(`[FALLBACK] ${FALLBACK_MODEL} 异常: ${e.message}`);
    return null;
  }
}

// v5.9.34: deepseek 主通道 (老板 11-13 令)。与 callFallbackAI 同端点同 key 池, 但作为主入口:
//   失败必须抛出(不吞)以便降级链接手; 单 key 尝试, key 层 cooldown 复用 keyPool 语义。
// v5.9.35: 官方 DeepSeek 主通道（文本+图全接；data URI 实测 11-13）。失败抛出降级，不吞错。
async function callDsOfficial(messages, options = {}) {
  const k = dsOfficialKey();
  if (!k) throw new Error("ds_official_key_missing");
  const body = { model: DS_OFFICIAL_MODEL, messages };
  if (options.max_tokens) body.max_tokens = options.max_tokens;
  if (options.temperature !== undefined) body.temperature = options.temperature;
  const r = await axios.post(DS_OFFICIAL_URL, body, {
    headers: { "Content-Type": "application/json", Authorization: `Bearer ${k}` },
    timeout: UPSTREAM_TIMEOUT_MS,
    validateStatus: () => true,
  });
  const content = r.data && r.data.choices && r.data.choices[0] && r.data.choices[0].message && r.data.choices[0].message.content;
  if (r.status >= 200 && r.status < 300 && content) {
    console.log(`[DS-OFFICIAL] OK model=${DS_OFFICIAL_MODEL} respLen=${content.length}`);
    return r.data;
  }
  throw new Error(`ds_official_failed status=${r.status} body=${typeof r.data === "string" ? r.data.slice(0, 120) : JSON.stringify(r.data).slice(0, 120)}`);
}
async function callDsPrimary(messages, options = {}) {
  if (!FALLBACK_MODEL) throw new Error("FALLBACK_MODEL empty");
  const k = keyPool.pickNext();
  if (!k) throw new Error("all keys cooling down");
  const body = { model: FALLBACK_MODEL, messages };
  if (options.max_tokens) body.max_tokens = options.max_tokens;
  if (options.temperature !== undefined) body.temperature = options.temperature;
  body.enable_thinking = false; // 同 callFallbackAI: deepseek 兼容端点接受该参数
  const r = await axios.post(`${UPSTREAM_BASE}${UPSTREAM_CHAT_PATH}`, body, {
    headers: { "Content-Type": "application/json", Authorization: `Bearer ${k.key}` },
    timeout: UPSTREAM_TIMEOUT_MS,
    validateStatus: () => true,
  });
  const content = r.data && r.data.choices && r.data.choices[0] && r.data.choices[0].message && r.data.choices[0].message.content;
  if (r.status >= 200 && r.status < 300 && content) {
    console.log(`[DS] deepseek 主通道 OK model=${FALLBACK_MODEL} respLen=${content.length}`);
    return r.data;
  }
  throw new Error(`ds_primary_failed status=${r.status} body=${typeof r.data === "string" ? r.data.slice(0, 120) : JSON.stringify(r.data).slice(0, 120)}`);
}

// ============ v5.9.25: GLM coding-plan 池 (老板 9/22 令) ============
const GLM_KEYS = (process.env.GLM_KEYS || "").split(",").map((s) => s.trim()).filter(Boolean);
const glmPool = {
  keys: GLM_KEYS.map((key, id) => ({ id, key, cooldownUntil: 0, failures: 0 })),
  rr: 0,
  pickNext: function () {
    const now = Date.now();
    const available = this.keys.filter((k) => k.cooldownUntil <= now);
    if (available.length === 0) {
      const soonest = this.keys.slice().sort((a, b) => a.cooldownUntil - b.cooldownUntil)[0];
      if (soonest) console.warn(`[GLM] 全部冷却中, 兜底使用 key#${soonest.id}`);
      return soonest || null;
    }
    const L = this.keys.length;
    available.sort((a, b) => {
      if (a.failures !== b.failures) return a.failures - b.failures;
      return ((a.id - this.rr + L) % L) - ((b.id - this.rr + L) % L);
    });
    this.rr = (this.rr + 1) % L;
    return available[0];
  },
  markSuccess(id) { const k = this.keys.find((x) => x.id === id); if (k) { k.cooldownUntil = 0; k.failures = 0; } },
  markFailed(id, status) {
    const k = this.keys.find((x) => x.id === id); if (!k) return;
    k.failures += 1;
    if (status === 401 || status === 403 || status === 429 || status >= 500) k.cooldownUntil = Date.now() + KEY_COOLDOWN_MS;
  },
  quarantine(id, why) {
    const k = this.keys.find((x) => x.id === id); if (!k) return;
    k.cooldownUntil = Number.POSITIVE_INFINITY; k.failures += 1;
    const alive = this.keys.filter((x) => x.cooldownUntil <= Date.now()).length;
    console.error(`[GLM] key#${id} 永久隔离 (${why}), 剩余 ${alive}/${this.keys.length}`);
  },
};
console.log(`[INIT] glm-pool loaded: ${glmPool.keys.length} keys, model=${GLM_MODEL}`);

// 消息里是否带图 (content 为数组且含 image_url) — coding 端点不支持视觉, 实测图片被丢弃
function messagesHaveImages(messages) {
  return (messages || []).some(
    (m) => Array.isArray(m.content) && m.content.some((p) => p && p.type === "image_url")
  );
}

// GLM coding 端点调用 (结构对齐 callQwenPool: 多 key 轮转 + cooldown + 401/403 隔离)。
//   关思考 = thinking:{type:'disabled'} (9/22 实测: 该端点不认 enable_thinking, 默认开思考)。
async function callGlmPool(messages, options = {}) {
  if (glmPool.keys.length === 0) throw new Error("GLM_KEYS empty");
  const maxRetries = Math.min(3, glmPool.keys.length);
  let lastErr = null;
  for (let i = 0; i < maxRetries; i++) {
    const k = glmPool.pickNext();
    if (!k) { throw new Error(`all_glm_keys_cooling_down`); }
    const body = { model: GLM_MODEL, messages, thinking: { type: "disabled" } };
    if (options.max_tokens) body.max_tokens = options.max_tokens;
    if (options.temperature !== undefined) body.temperature = options.temperature;
    try {
      const r = await axios.post(`${GLM_BASE}/chat/completions`, body, {
        headers: { "Content-Type": "application/json", Authorization: `Bearer ${k.key}` },
        timeout: UPSTREAM_TIMEOUT_MS,
        validateStatus: () => true,
      });
      if (r.status >= 200 && r.status < 300) {
        glmPool.markSuccess(k.id);
        return r.data;
      }
      const preview = typeof r.data === "string" ? r.data.slice(0, 200) : JSON.stringify(r.data).slice(0, 200);
      lastErr = `status=${r.status} body=${preview}`;
      console.warn(`[GLM] key#${k.id} failed: ${lastErr}, trying next`);
      glmPool.markFailed(k.id, r.status);
      if (r.status === 401 || r.status === 403) { glmPool.quarantine(k.id, `status=${r.status}`); continue; }
    } catch (e) {
      lastErr = e.message;
      console.warn(`[GLM] key#${k.id} exception: ${e.message}`);
      if (e.code === "ECONNABORTED" || /timeout/i.test(e.message)) {
        throw new Error(`upstream_timeout: ${e.message}`); // 同 A31 结论: 超时换 key 无用
      }
      glmPool.markFailed(k.id, 0);
    }
  }
  throw new Error(`glm_all_keys_failed: ${lastErr}`);
}

// 对外唯一入口 (v5.9.25 路由): GLM_PRIMARY=1 时文本请求走 GLM coding-plan 主池;
//   带图请求永远走 DashScope qwen (coding 端点不支持视觉, 实测图片被丢);
//   glm 未开启/挂/无 key → DashScope qwen 池 → 仍挂则 deepseek 备胎 (老链路语义零改动)。
//   注意 glm 主模式下 options.model 会是 "glm-…" 名, 调 DashScope 前必须换成 QWEN_MODEL。
async function callUpstreamAI(messages, options = {}) {
  const hasImages = messagesHaveImages(messages);
  const glmUsable = GLM_PRIMARY && glmPool.keys.length > 0 && !hasImages;
  // v5.9.35 老板 11-13 令: 官方 DeepSeek (deepseek-flash) 为最高优先主通道, 文本+图全接;
  //   失败降级百炼 DS → glm → qwen。官方 key 缺失时静默跳过（不报错，走既有链）。
  if (DS_PRIMARY) {
    try {
      return await callDsOfficial(messages, options);
    } catch (e) {
      console.warn(`[DS-OFFICIAL] 主通道失败 (${String(e.message).slice(0, 120)}) → 降级下一层`);
    }
  }
  // v5.9.34 老板 11-13 令: deepseek flash 主通道 (纯文本), 失败降级 glm 兜底;
  //   带图请求不走 DS (deepseek 不支持视觉), 维持 qwen 池不变
  if (DS_PRIMARY && !hasImages && FALLBACK_MODEL) {
    try {
      return await callDsPrimary(messages, options);
    } catch (e) {
      console.warn(`[DS] deepseek 主通道失败 (${String(e.message).slice(0, 120)}) → 回退 GLM 兜底`);
    }
  }
  if (glmUsable) {
    try {
      return await callGlmPool(messages, options);
    } catch (e) {
      console.warn(`[GLM] 主通道失败 (${String(e.message).slice(0, 120)}) → 回退 DashScope qwen`);
    }
  }
  const dm = { ...options };
  if (!dm.model || String(dm.model).startsWith("glm")) dm.model = QWEN_MODEL;
  try {
    return await callQwenPool(messages, dm);
  } catch (e) {
    const fb = await callFallbackAI(messages, dm, e.message);
    if (fb) return fb;
    throw e;
  }
}

// ========================================================================
// 路由
// ========================================================================
const app = express();

// A38 发布安全: 每 user 每分钟 N 次请求 (防单 JWT 洪水调用)
const _rlBuckets = new Map(); // userId -> {count, resetAt}
// 环境变量写坏时 parseInt → NaN, 而 NaN 的比较恒为 false = **限流被静默关掉**
const RL_PER_MIN = Number.isFinite(parseInt(process.env.RATE_LIMIT_PER_MIN || "30", 10))
  ? parseInt(process.env.RATE_LIMIT_PER_MIN || "30", 10)
  : 30;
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

// 内存表定期清理 (_userCache / _rlBuckets 原本只增不减 → 用户数上来就是 O(用户数) 常驻内存)
const _sweep = setInterval(() => {
  const now = Date.now();
  for (const [k, v] of _userCache.entries()) {
    if (!v || now - v.cachedAt > 3600 * 1000) _userCache.delete(k);
  }
  for (const [k, v] of _rlBuckets.entries()) {
    if (!v || now > v.resetAt) _rlBuckets.delete(k);
  }
}, 10 * 60 * 1000);
if (_sweep.unref) _sweep.unref();

// CORS

// A38: user plan/active 60s 内存缓存, 避免每请求查 auth 服务
const _userCache = new Map(); // userId -> {plan, active, cachedAt}
const AUTH_URL = process.env.AUTH_URL || 'http://127.0.0.1:4460';

// ============================================================================
// 2026-11-28 企微版上市: 双产品线 (weike=微客AI助手/个人微信, wecom=微客企微AI助手)。
//   · 所有未带 X-Product-Line / product_line 的请求一律按 weike —— 存量客户端 100% 零回退;
//   · 档位查询/额度账本/日限频键全按线隔离: wecom 账本键走 quota.ledgerKey('wecom:<uid>'),
//     60s 缓存键 wecom/qianniu 加前缀 (绝不把一条线的档位缓存喂给另一条线的客户);
//   · 未知值一律落 weike —— 拼错标头绝不能把客户落到另一条线的账上。
// 2026-12-06 千牛版上市: 第三线 qianniu (微客AI助手·千牛版, 独立仓独立身份)。
// ============================================================================
const PRODUCT_LINES = new Set(["weike", "wecom", "qianniu"]);
function productLineOf(req) {
  const raw = String(
    (req && req.headers && req.headers["x-product-line"]) ||
    (req && req.body && req.body.product_line) ||
    (req && req.query && req.query.product_line) ||
    ""
  ).trim().toLowerCase();
  return PRODUCT_LINES.has(raw) ? raw : "weike";
}

// 取用户档位。三条铁律:
//   ① auth 说"查不出来"时, 绝不凭空造一个付费档位 (旧码 fallback = {plan:'std', active:true},
//      任何人只要赶上 auth 抖动/被打挂, 就能拿到 2800 条/月的免费额度);
//   ② 也绝不把"查不出来"当成"没付费" (旧码 auth 的 active:false 会被直接采纳,
//      而 auth 在查库失败时也返回 active:false → 一次 DB 抖动会把所有付费客户降级);
//   ③ 优先沿用"上一次确实查到过"的档位 → 付费客户不会因为一次网络抖动被限流。
async function getUserPlanActive(userId, token, productLine = 'weike') {
  const line = productLine === 'wecom' || productLine === 'qianniu' ? productLine : 'weike';
  // 2026-11-28 双产品线: 缓存键按线隔离 (wecom/qianniu 加前缀) —— 绝不把一条线的档位缓存喂给另一条线
  const cacheKey = line === 'weike' ? String(userId) : `${line}:${userId}`;
  const now = Date.now();
  const cached = _userCache.get(cacheKey);
  if (cached && now - cached.cachedAt < 60000) return cached;
  let determinate = false;
  try {
    // 用调用方的 JWT 调 auth /api/auth/verify 拿 active/plan (需要同一个 JWT_SECRET)
    // 2026-11-28: verify 带产品线 → auth 按 (UserId, ProductLine) 查证, wecom 客户拿 wecom 证
    const r = await axios.get(`${AUTH_URL}/api/auth/verify`,
      { headers: { Authorization: `Bearer ${token}`, "X-Product-Line": line }, timeout: 5000, validateStatus: () => true });
    if (r.status >= 200 && r.status < 300 && r.data && r.data.data) {
      const acct = r.data.data.account || {};
      // auth 把"查库失败"也包成 200 + active:false (status=unknown) —— 那不是"客户没付费"
      const unknown = acct.status === "unknown" || acct.reason === "query_failed";
      if (!unknown) {
        // v5.8.17 (老板 9/14 "月额度应按购买时间按月刷新"):
        //   账期锚点 = License.ActivatedAt (购买/激活时刻), 由 auth 的 verify 带出来。
        //   旧码只取 plan/active, 把 activated_at 丢了 → quota 只能按自然月切。
        //   续费是同一条 License 顺延(锚点不变), 升级是换新证并把 ActivatedAt 写成当下
        //   (= 升级当场重开一个账期), 两者都符合客户直觉。
        const activatedAt = acct.activated_at ? new Date(acct.activated_at).getTime() : NaN;
        const entry = {
          plan: acct.plan || "none",
          active: acct.active === true,
          activatedAt, // NaN = 无锚点 → quota 退回自然月 (老行为, 不会漏算)
          // v5.8.18: 带上判定原因 (expired / no_license / inactive), 供"到期硬停"给出准确
          //   文案 (试用到期 vs 套餐到期 vs 从未激活), 而不是写死一句话。
          reason: acct.reason || (acct.active === true ? null : "inactive"),
          good: true,
          cachedAt: now,
        };
        if (!Number.isFinite(activatedAt)) {
          console.warn(`[QUOTA] uid=${userId} account.activated_at 缺失/非法 (${acct.activated_at}) → 月池按自然月切`);
        }
        _userCache.set(cacheKey, entry);
        return entry;
      }
      console.warn(`[QUOTA] auth 未能判定 uid=${userId} line=${line} (status=${acct.status}) → 走降级路径`);
    } else {
      console.warn(`[QUOTA] auth 非 2xx uid=${userId} status=${r.status}`);
    }
  } catch (e) {
    console.warn('[QUOTA] getUserPlanActive FAIL:', e.message);
  }
  // v5.8.17: 降级时必须把上次已知的账期锚点一起沿用 —— 否则 auth 抖一下, 该客户的月池
  //   就从"购买日账期"退回"自然月账期", 账期键一变会被当成跨期 → 计数被清零 (白送一个月)。
  const kept = cached
    ? { plan: cached.plan, active: cached.active, activatedAt: cached.activatedAt, good: false, cachedAt: now }
    : { plan: 'none', active: false, activatedAt: NaN, good: false, cachedAt: now };
  if (cached) {
    console.warn(`[QUOTA] uid=${userId} line=${line} 降级: 沿用上次已知档位 plan=${kept.plan} active=${kept.active}`);
  } else {
    console.warn(`[QUOTA] uid=${userId} line=${line} 降级: 无历史档位可沿用 → 按未激活处理`);
  }
  _userCache.set(cacheKey, kept);
  return kept;
}

// ============================================================================
// v5.8.18 (老板 9/14 令 "到期需要强制停止AI回复") → **v3 改版 (老板 2026-11-25 付费体系定版)**:
//   v5.8.18~v5.9.60 的行为: 确定的到期/未激活 → 402 硬停。
//   v3 起: 到期/未激活**不再硬停**, 就地降级免费层 (plan='free': 20 条/天, 0 点重置)。
//   理由: ① 100% 必回铁律 —— 客户微信不能因为到期突然全哑 (硬停恰好违反它);
//         ② 免费层上线后,「到期」的自然归宿就是免费版, 硬停只是把同一件事做得更难看。
//   边界不变: 判定仍走 licenseGate, **只认 auth 的确定答复** (good===true); auth 抖动
//   (good=false) 绝不降级 —— 那会把付费客户误按 20 条/天限死 (不该停却停的老事故)。
//   降级只改本次请求的 planActive (plan=free/active=true), 不落库不动 License;
//   下游 consume/deduct/peek 按 normalize('free') → TIER_QUOTAS.free 扣。
//   (客户端契约同步在 5.9.61: limits.rs 不再把 license_expired 当停发信号。
//    老客户端收到 quota_daily 429 的文案「今日回复已达上限」语义依然成立。)
// ============================================================================
const licenseGate = require("./license_gate");

function licenseBlocked(res, planActive) {
  const blocked = licenseGate.hardBlockReason(planActive);
  if (!blocked) return false;
  if (planActive && planActive.good === true) {
    planActive.plan = "free";
    planActive.active = true;
    planActive.reason = null;
    console.log(`[LICENSE] 到期/未激活 → 降级免费层 30条/天 (原=${blocked.reason})`);
  }
  return false; // v3: 永不硬停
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
  // 2026-11-28 企微版: 追加 X-Product-Line (双产品线客户端共用本服务, 按线分账)
  res.setHeader("Access-Control-Allow-Headers", "Content-Type,Authorization,X-Product-Line");
  if (req.method === "OPTIONS") {
    res.writeHead(200);
    return res.end();
  }
  next();
});

// ========================================================================
// 决策大脑上云 (v5.9.19, 老板 9/20 拍板 "1,2,3都上云"): 三接口详见 src/brain.js
//   GET  /api/brain/config  拟人参数下发 / GET /api/brain/corpus 出厂语料下发
//   POST /api/brain/decide  云端决策 (组提示词+调LLM, 模板收归服务端)
//   闸与账与 /api/ai/chat 同口径 (auth/rateLimit/license 402/quota.consume+refund),
//   deps 注入复用本文件现有实现, 不绕任何一道。回滚 = 删掉这一段挂载 + restart。
// ========================================================================
app.use(require("./brain").makeBrainRouter({
  authMiddleware,
  rateLimit,
  callUpstreamAI,
  getUserPlanActive,
  productLineOf, // 2026-11-28 双产品线: brain 路由按线查档/记账 (weike 缺省零回退)
  licenseBlocked,
  licenseGate,
  quota,
  UPSTREAM_MODEL,
  DEFAULT_MAX_TOKENS,
  embedViaKeyPool,
}));

// 健康检查
app.get("/health", (req, res) => {
  const _degraded = typeof quota.isDegraded === "function" ? quota.isDegraded() : false;
  // 安全审计 P2-2 (9/8): /health 公开响应不再泄露 key 池容量指纹;
  // 完整 key 池状态移至 /internal/health (环回 + INTERNAL_TOKEN)
  res.json({
    status: "ok",
    service: "wechatbot-ai",
    model: UPSTREAM_MODEL,
    // 额度账本状态: 状态文件读不出来时为 "degraded" (计数已丢, 需人工恢复)。
    //   不含任何 key 池指纹, 可以公开。
    quota_state: _degraded ? "degraded" : "ok",
    uptime: process.uptime(),
    time: new Date().toISOString(),
  });
});

// POST /api/ai/chat
//   请求: {message: {messages, model?, max_tokens?, temperature?}}
//   响应: OpenAI 兼容 {success, choices:[{message:{content, role}, index, finish_reason}], model, content}

// A38: quota 状态查询 (前端仪表盘用, 不消耗)
app.get("/api/ai/quota", authMiddleware, async (req, res) => {
  // Express 4 不会接住 async 处理函数抛出的异常 (变成 unhandledRejection, 新版 Node 会直接结束进程),
  //   而这里要查 auth 服务 → 必须自己兜住。
  try {
    const userId = req.user.user_id;
    const token = req.headers.authorization.replace(/^Bearer\s+/i, '');
    const productLine = productLineOf(req); // 缺省 weike
    const planActive = await getUserPlanActive(userId, token, productLine);
    const info = quota.peek(userId, planActive.plan, planActive.active, planActive.activatedAt, productLine);
    // v5.8.18: 把"授权状态"单独喂给客户端 —— 客户端据此在界面上显示"套餐已到期, AI 回复已停止"
    //   并本地停发 (不再每条消息都白打一次上游)。unknown 表示鉴权服务当前判不了, 客户端
    //   不得据此停发 (与 licenseBlocked 同一条边界: 只有确定的 inactive 才算数)。
    res.json({
      success: true,
      user_id: userId,
      product_line: productLine, // 客户端可回显自检 (拿错线当场能看出来)
      plan: planActive.plan,
      active: planActive.active,
      license_state: licenseGate.licenseStateOf(planActive),
      license_reason: planActive.reason || null,
      ...info,
    });
  } catch (e) {
    console.error("[QUOTA-API] ERROR", e);
    res.status(500).json({ success: false, error: "quota_query_failed" });
  }
});

// A40(9/4): text-embedding-v3 (512 维). 老板 9/5 拍板 v5.5.5-poc3 切换 qwen3.7-text-embedding-flash (0.063 元/百万向量, 比 v4 多语言+AIRBench-zh 提升)
//   复用 DashScope keyPool 6 keys + cooldown 30s + JWT 鉴权
//   老板拍板: 双路并行取高分 (关键词 + embedding), 0.0007 元/千 token
// [BRAIN-EMBED-V1] 2026-11-13 企微桥线知识库语义向量：/api/brain/embed 孪生端点的核心（与下方 /api/embed 同 keyPool 同上游同参数，
// 桥持 brain token 走 brain.js 路由进这里；桌面端 /api/embed 一行未动）。返回 {vectors, usage}，失败 throw（路由层统一 503）。
async function embedViaKeyPool(texts, dimension) {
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
      input: texts,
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
        const vectors = r.data.data.map(d => d.embedding);   // 按输入顺序返回向量
        return { vectors, usage: r.data.usage || null };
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
}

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
    // 批量上限: 旧码数组长度不设限 → 一个请求可以塞进成千上万条文本, 直接烧付费 key 池
    if (arr.length > MAX_EMBED_BATCH) {
      return res.status(400).json({ success: false, error: `texts 最多 ${MAX_EMBED_BATCH} 条/次` });
    }
    // 订阅闸: embedding 不消耗回复条数 (它是索引类调用, 不该挤占客户的回复额度),
    //   但必须要求有效订阅 —— 旧码这里既没有 quota 也没有 active 校验, 未付费账号
    //   可以用付费 key 池无限量刷 embedding。
    // 9/15 夜班对齐 (残留项收敛): 原写法「pa 未激活即拦」在鉴权不确定 (good=false) 时也拦,
    //   与回复主链 license_gate 的安全边界不一致 —— 鉴权服务抖一下, 付费客户的商品学习/嵌入
    //   就全停。现复用同一判据: 只拦"确定 inactive" (good===true && active===false),
    //   状态码 402 (客户端 send_authed 把 401/403 当令牌失效会引发重登风暴)。
    {
      const uid = req.user.user_id;
      const tok = req.headers.authorization.replace(/^Bearer\s+/i, '');
      const pa = await getUserPlanActive(uid, tok, productLineOf(req)); // 按线查证 (缺省 weike)
      if (licenseGate.shouldHardBlock(pa)) {
        const r = licenseGate.hardBlockReason(pa);
        return res.status(402).json({ success: false, error: "license_expired", license_expired: true, reason: r.reason, message: r.message });
      }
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

function kdDailyTake(userId, productLine = 'weike') {
  // 2026-11-28 双产品线: 日限频键按线隔离 (wecom 加前缀), weike 保持裸 uid
  const key = productLine === 'weike' ? String(userId) : `${productLine}:${String(userId)}`;
  const day = new Date().toISOString().slice(0, 10); // UTC 日切, 与 quota.js 口径一致
  const cur = _kdDaily.get(key);
  if (!cur || cur.day !== day) {
    if (_kdDaily.size > 20000) _kdDaily.clear(); // 防无界增长
    _kdDaily.set(key, { day, count: 1 });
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
    const _pa = await getUserPlanActive(req.user.user_id, _tk, productLineOf(req)); // 按线查证 (缺省 weike)
    // R2-P1-C2 (二轮审计 9/29): 过期的 pro/unl 用户 plan 字符串不变, 只判档位拦不住 →
    //   到期硬停与 chat/tts 同口径 (402 + license_expired, 客户端契约见 license_gate.js 头注释)。
    if (licenseGate.shouldHardBlock(_pa)) {
      const r = licenseGate.hardBlockReason(_pa);
      return res.status(402).json({ success: false, error: "license_expired", license_expired: true, reason: r.reason, message: r.message });
    }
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
    const q = kdDailyTake(req.user.user_id, productLineOf(req)); // 按线隔离日限频键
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


// ========================================================================
// 语音复刻代理 (v5.9.0 老板 9/16 拍板) — POST /api/tts/enroll | /api/tts/synthesize
//   场景: 店主录一段自己的声音 → 复刻成专属音色 → AI 回复用该音色发微信语音消息。
//   纪律: DASHSCOPE key 只在本服务 (复用 keyPool), 客户端零 key;
//         音频 base64 直进直出, 不落 ECS 磁盘; 复刻登记低频高价值, 按账号日限流
//         (百炼每账号 1000 个音色上限, 且 TTS 3 RPS, 防刷是必须的)。
// ========================================================================
const TTS_DASH_ROOT = UPSTREAM_BASE.replace("/compatible-mode/v1", "");
const TTS_MODEL_DEFAULT = process.env.TTS_MODEL_DEFAULT || "qwen-audio-3.0-tts-plus"; // v5.9.1 老板 9/17 拍板: 预设音色切最新 Plus
const TTS_MODEL_FLASH = "qwen-audio-3.0-tts-flash"; // 9/17 前登记的复刻音色都在 flash, 按前缀路由回去 (音色跨模型不可用)
const TTS_TEXT_MAX = parseInt(process.env.TTS_TEXT_MAX || "300", 10); // ~30s 语音上限 (5字/秒)
const ENROLL_PER_USER_PER_DAY = parseInt(process.env.ENROLL_PER_USER_PER_DAY || "6", 10);
const SYNTH_PER_USER_PER_DAY = parseInt(process.env.SYNTH_PER_USER_PER_DAY || "600", 10);
// 预设音色白名单 (客户端下拉用); 复刻音色一律以模型名开头, 走前缀规则放行
const TTS_PRESET_VOICES = (process.env.TTS_PRESET_VOICES || "longanlingxin,longanlufeng").split(","); // plus 系统音色: 灵心(女)/鲁风(男)
const TTS_PRESET_LEGACY = { Cherry: "longanlingxin", Nofish: "longanlingxin", Jennifer: "longanlingxin", Ethan: "longanlufeng" }; // 5.9.0 旧客户端兼容
const _ttsDaily = new Map(); // uid -> { day, enroll, synth }  (进程内计数, 重启归零可接受)
function ttsDailyBump(uid, field, cap, productLine = 'weike') {
  // 2026-11-28 双产品线: 日限频键按线隔离 (wecom 加前缀), weike 保持裸 uid
  const key = productLine === 'weike' ? String(uid) : `${productLine}:${String(uid)}`;
  const day = new Date().toISOString().slice(0, 10);
  let b = _ttsDaily.get(key);
  if (!b || b.day !== day) { b = { day, enroll: 0, synth: 0 }; _ttsDaily.set(key, b); }
  if (b[field] >= cap) return false;
  b[field] += 1;
  return true;
}
async function ttsLicenseGate(req, res) {
  const uid = req.user.user_id;
  const tok = req.headers.authorization.replace(/^Bearer\s+/i, "");
  const pa = await getUserPlanActive(uid, tok, productLineOf(req)); // 按线查证 (缺省 weike)
  if (licenseGate.shouldHardBlock(pa)) {
    const r = licenseGate.hardBlockReason(pa);
    res.status(402).json({ success: false, error: "license_expired", license_expired: true, reason: r.reason, message: r.message });
    return false;
  }
  // 专业版门禁 (P0 修复 9/28: 语音合成/复刻是 pro/unl 专属, 旧闸只判到期不判档位,
  //   std/trial 客户拿自己 JWT 直接 curl 即可白烧 DashScope 额度; 档位闸此前只在客户端
  //   limits.rs voice_feature_enabled 一处, 改包/旧包即绕过 —— 这里是纵深防御)。
  // 判档口径与同文件 express (:830) / weather (:1383) 完全一致: plan 含 unl 或 pro 放行,
  //   其余一律 403 拒绝; auth 不可达时 getUserPlanActive 兜底 plan 非 pro/unl → 拒绝(安全侧)。
  // 响应形态照 express/weather 同款 (status 403 + error "*_plan_required" + message), 客户端可识别。
  const _plan = String(pa.plan || "std").toLowerCase();
  if (!_plan.includes("unl") && !_plan.includes("pro")) {
    console.warn(`[TTS] plan_gated user=${uid} plan=${_plan}`);
    res.status(403).json({ success: false, error: "tts_plan_required", message: "语音合成/复刻为专业版功能" });
    return false;
  }
  return true;
}
async function ttsDashPost(path, body) {
  if (keyPool.keys.length === 0) throw new Error("DASHSCOPE_KEYS empty");
  let lastErr = null;
  for (let i = 0; i < Math.min(3, keyPool.keys.length); i++) {
    const k = keyPool.pickNext();
    if (!k) break;
    try {
      const r = await axios.post(TTS_DASH_ROOT + path, body, {
        headers: { "Content-Type": "application/json", Authorization: "Bearer " + k.key },
        timeout: 60000,
        validateStatus: () => true,
      });
      if (r.status >= 200 && r.status < 300) { keyPool.markSuccess(k.id); return r.data; }
      lastErr = "status=" + r.status + " body=" + JSON.stringify(r.data).slice(0, 200);
      keyPool.markFailed(k.id, r.status);
      if (r.status === 401 || r.status === 403) break; // 该 key 永久失效, 换池内重试无意义
    } catch (e) {
      lastErr = e.message;
      keyPool.markFailed(k.id, 0);
    }
  }
  throw new Error("tts_upstream_failed: " + lastErr);
}

// 登记复刻音色: { audio: "<base64 WAV>", target_model? } -> { voice_id }
app.post("/api/tts/enroll", authMiddleware, rateLimit, async (req, res) => {
  try {
    if (!(await ttsLicenseGate(req, res))) return;
    const uid = req.user.user_id;
    if (!ttsDailyBump(uid, "enroll", ENROLL_PER_USER_PER_DAY, productLineOf(req))) {
      return res.status(429).json({ success: false, error: "enroll_daily_limit", message: "今日复刻次数已用完, 请明天再试" });
    }
    const audio = (req.body || {}).audio;
    if (typeof audio !== "string" || audio.length < 1000) {
      return res.status(400).json({ success: false, error: "audio 必填 (base64 WAV, 建议 10-30 秒)" });
    }
    if (audio.length > 4500000) { // ~3.3MB 原始音频, 撞 4mb JSON 上限前的合理护栏
      return res.status(413).json({ success: false, error: "audio 太大 (请控制在 60 秒内)" });
    }
    const target = (req.body || {}).target_model || TTS_MODEL_DEFAULT;
    if (!/^[a-z0-9.\-]+$/i.test(target)) return res.status(400).json({ success: false, error: "target_model 非法" });
    const prefix = "wk" + String(uid).replace(/[^0-9]/g, "").slice(-6); // 百炼要求 prefix, 账号尾号可溯源
    const data = await ttsDashPost("/api/v1/services/audio/tts/customization", {
      model: "voice-enrollment",
      input: { action: "create_voice", target_model: target, prefix, url: "data:audio/wav;base64," + audio },
    });
    const voiceId = data && data.output && data.output.voice_id;
    if (!voiceId) {
      return res.status(502).json({ success: false, error: "no_voice_id", upstream: JSON.stringify(data).slice(0, 200) });
    }
    console.log("[TTS] enroll uid=" + uid + " voice=" + voiceId + " in_bytes=" + audio.length);
    res.json({ success: true, voice_id: voiceId, target_model: target });
  } catch (e) {
    console.error("[TTS] enroll ERROR:", e.message);
    res.status(503).json({ success: false, error: e.message });
  }
});

// 合成语音: { text, voice } -> { audio_url } (URL 客户端直接下载, 服务端不中转音频字节)
app.post("/api/tts/synthesize", authMiddleware, rateLimit, async (req, res) => {
  try {
    if (!(await ttsLicenseGate(req, res))) return;
    const uid = req.user.user_id;
    if (!ttsDailyBump(uid, "synth", SYNTH_PER_USER_PER_DAY, productLineOf(req))) {
      return res.status(429).json({ success: false, error: "synth_daily_limit", message: "今日语音合成次数已用完" });
    }
    const text = (req.body || {}).text;
    const voice = (req.body || {}).voice;
    if (typeof text !== "string" || !text.trim()) return res.status(400).json({ success: false, error: "text 必填" });
    if (text.length > TTS_TEXT_MAX) return res.status(400).json({ success: false, error: "text 最多 " + TTS_TEXT_MAX + " 字 (单条语音 ≤30 秒)" });
    if (typeof voice !== "string" || !voice.trim()) return res.status(400).json({ success: false, error: "voice 必填" });
    // v5.9.1: 旧预设名映射到 plus 系统音色; flash 复刻按前缀路由回 flash, 其余走 plus
    let voiceName = voice;
    if (!TTS_PRESET_VOICES.includes(voiceName) && TTS_PRESET_LEGACY[voiceName]) voiceName = TTS_PRESET_LEGACY[voiceName];
    const preset = TTS_PRESET_VOICES.includes(voiceName);
    const clonedPlus = voiceName.indexOf(TTS_MODEL_DEFAULT + "-") === 0; // 复刻音色形态: <model>-<prefix>-<id>
    const clonedFlash = !preset && !clonedPlus && voiceName.indexOf(TTS_MODEL_FLASH + "-") === 0;
    if (!preset && !clonedPlus && !clonedFlash) return res.status(400).json({ success: false, error: "voice 不在可用范围" });
    const useModel = clonedFlash ? TTS_MODEL_FLASH : TTS_MODEL_DEFAULT;
    const data = await ttsDashPost("/api/v1/services/audio/tts/SpeechSynthesizer", {
      model: useModel, input: { text, voice: voiceName }, parameters: { format: "wav", sample_rate: 24000 },
    });
    const url = data && data.output && data.output.audio && data.output.audio.url;
    if (!url) {
      return res.status(502).json({ success: false, error: "no_audio_url", upstream: JSON.stringify(data).slice(0, 200) });
    }
    res.json({ success: true, audio_url: url, voice: voiceName, model: useModel });
  } catch (e) {
    console.error("[TTS] synth ERROR:", e.message);
    res.status(503).json({ success: false, error: e.message });
  }
});

// 可用音色列表 (客户端下拉): 预设 + 本账号已登记的复刻音色由客户端本地记录, 不在此返回

// ========================================================================
// 扫码手机录制中转 (v5.9.0 老板 9/16 三路设计之"备选") — PC 创建会话 → 手机录 → PC 取回
//   流程: PC 带 token POST /create 得 sid → 手机打开 /microai/voice-rec/?sid=..
//         (静态 HTTPS 页, 页内 MediaRecorder 录音并转 16k WAV) → 匿名 POST /upload?sid=..
//         → PC 轮询 GET /status?sid=.. 取走 base64 WAV (取走即删, 一票一用)。
//   安全: create 需登录; sid 32hex 随机; 内存 Map 15 分钟 TTL; 上传 ≤5MB; 匿名仅凭 sid。
// ========================================================================
const VOICE_RELAY_TTL_MS = 15 * 60 * 1000;
const VOICE_RELAY_MAX_B64 = 5 * 1024 * 1024; // ~3.6MB 原始 (60s@16k 绰绰有余)
const _voiceRelay = new Map(); // sid -> { owner, audio, mime, created, taken }
function voiceRelaySweep() {
  const now = Date.now();
  for (const [k, v] of _voiceRelay) if (now - v.created > VOICE_RELAY_TTL_MS) _voiceRelay.delete(k);
}
app.post("/api/voice-relay/create", authMiddleware, rateLimit, async (req, res) => {
  try {
    voiceRelaySweep();
    if (_voiceRelay.size > 2000) { _voiceRelay.clear(); } // 兜底防内存膨胀 (正常远达不到)
    // R2-P2-C2 (二轮审计 9/29): upload 匿名 + 会话驻留内存 15min — 无 owner 上限时单账号
    //   30 create/min × 15min ≈ 450 会话 × 4MB ≈ 1.8GB, 两三个免费号即可把 3.4G 小机打到
    //   OOM 全员断服。每账号未取会话 ≤5 切断该量 (正常单录 ≤2 条)。
    const mine = [..._voiceRelay.values()].filter((v) => v.owner === req.user.user_id && !v.taken).length;
    if (mine >= 5) {
      return res.status(429).json({ success: false, error: "too_many_sessions", message: "未完成的录音会话过多, 请稍后再试" });
    }
    const sid = require("crypto").randomBytes(16).toString("hex");
    _voiceRelay.set(sid, { owner: req.user.user_id, audio: null, mime: "", created: Date.now(), taken: false });
    res.json({ success: true, sid, expires_in: 900 });
  } catch (e) {
    console.error("[VOICE-RELAY] create ERROR:", e.message);
    res.status(503).json({ success: false, error: e.message });
  }
});
app.post("/api/voice-relay/upload", async (req, res) => {
  try {
    voiceRelaySweep();
    const sid = String((req.query && req.query.sid) || "");
    const rec = _voiceRelay.get(sid);
    if (!rec) return res.status(404).json({ success: false, error: "session_not_found", message: "二维码已过期，请在电脑上重新生成" });
    if (rec.audio) return res.status(409).json({ success: false, error: "already_uploaded" });
    const audio = (req.body || {}).audio;
    if (typeof audio !== "string" || audio.length < 1000) return res.status(400).json({ success: false, error: "audio 必填 (base64 WAV)" });
    if (audio.length > VOICE_RELAY_MAX_B64) return res.status(413).json({ success: false, error: "audio 太大" });
    rec.audio = audio;
    rec.mime = String((req.body || {}).mime || "audio/wav").slice(0, 40);
    console.log("[VOICE-RELAY] upload sid=" + sid.slice(0, 8) + ".. bytes=" + audio.length);
    res.json({ success: true });
  } catch (e) {
    console.error("[VOICE-RELAY] upload ERROR:", e.message);
    res.status(503).json({ success: false, error: e.message });
  }
});
app.get("/api/voice-relay/status", authMiddleware, async (req, res) => {
  try {
    voiceRelaySweep();
    const sid = String((req.query && req.query.sid) || "");
    const rec = _voiceRelay.get(sid);
    if (!rec) return res.json({ success: true, ready: false, expired: true });
    // 归属校验 (P0 修复 9/28: 旧码拿到 sid 即返音频 —— sid 虽随机, 但一旦被截获/分享,
    //   任意登录账号可凭他人 sid 取走录音内容; create 时 owner 记的是 req.user.user_id (:1088),
    //   这里对照当前令牌身份, 非归属者 403 拒绝)。
    if (rec.owner !== req.user.user_id) {
      console.warn(`[VOICE-RELAY] status not_owner sid=${sid.slice(0, 8)}.. requester=${req.user.user_id}`);
      return res.status(403).json({ success: false, error: "session_not_owner", message: "无权读取该录制会话" });
    }
    if (!rec.audio) return res.json({ success: true, ready: false, expired: false });
    const audio = rec.audio;
    _voiceRelay.delete(sid); // 取走即删 (一票一用)
    res.json({ success: true, ready: true, audio, mime: rec.mime });
  } catch (e) {
    console.error("[VOICE-RELAY] status ERROR:", e.message);
    res.status(503).json({ success: false, error: e.message });
  }
});

app.post("/api/tts/voices", authMiddleware, async (req, res) => {
  res.json({ success: true, presets: TTS_PRESET_VOICES, model: TTS_MODEL_DEFAULT, text_max: TTS_TEXT_MAX });
});

app.post("/api/ai/chat", authMiddleware, rateLimit, async (req, res) => {
  // ===== 1) 先校验请求体, 再扣费 =====
  //   旧码是"先 quota.consume 再校验 message" → 参数写错(400)、图片超限(400)都照样扣一条, 且不退还。
  const { message } = req.body || {};
  if (!message || !Array.isArray(message.messages) || message.messages.length === 0) {
    return res.status(400).json(err(400, "message.messages 必填"));
  }
  if (message.messages.length > MAX_CHAT_MESSAGES) {
    return res.status(400).json(err(400, `message.messages 过多 (最多 ${MAX_CHAT_MESSAGES} 条)`));
  }
  const _totalChars = message.messages.reduce(
    (n, m) => n + (m && typeof m.content === "string" ? m.content.length : 0), 0);
  if (_totalChars > MAX_CHAT_CHARS) {
    return res.status(400).json(err(400, `单次请求文本过长 (最多 ${MAX_CHAT_CHARS} 字)`));
  }
  // max_tokens 由服务端封顶: 旧码原样透传客户端传的值 → 一条 quota 可以换来模型上限那么大的账单
  const _reqMax = parseInt(message.max_tokens, 10);
  const _maxTokens = Math.min(
    Math.max(Number.isFinite(_reqMax) && _reqMax > 0 ? _reqMax : DEFAULT_MAX_TOKENS, 64),
    MAX_OUTPUT_TOKENS
  );

  // ===== 2) 额度闸 (按 user_id 月度限额, 与客户端 limits.rs 四档对齐) =====
  const userId = req.user.user_id;
  const productLine = productLineOf(req); // 缺省 weike (2026-11-28 双产品线分账)
  // 拿 active/plan: 内存 60s 缓存, 命中即放, 未命中查 auth 服务
  const token = req.headers.authorization.replace(/^Bearer\s+/i, '');
  const planActive = await getUserPlanActive(userId, token, productLine);
  // 2.0) v5.8.18 到期硬闸 (老板 9/14 "到期需要强制停止AI回复"): 确定的到期/未激活 → 直接停,
  //   且**不扣额度** (先于 consume, 否则每次被拒都白扣一条)。判定与放行边界见 licenseBlocked。
  if (licenseBlocked(res, planActive)) {
    console.warn(`[LICENSE] uid=${userId} line=${productLine} 硬停 AI 回复 (reason=${planActive.reason || 'inactive'} plan=${planActive.plan})`);
    return;
  }
  const quotaResult = quota.consume(userId, planActive.plan, planActive.active, planActive.activatedAt, productLine);
  if (!quotaResult.ok) {
    console.warn(`[QUOTA] userId=${userId} REJECT ${quotaResult.reason} (tier=${quotaResult.quota_info.tier} month=${quotaResult.quota_info.month_used}/${quotaResult.quota_info.monthly})`);
    return res.status(429).json({
      success: false,
      error: quotaResult.reason,
      // v3: 周额度取消 (付费=整月到账), 撞月墙文案改月口径; 到期不再出现在这里 (已降级免费层)
      message: quotaResult.reason === 'quota_daily'
        ? "今日回复已达上限, 请明天再试"
        : "本月额度已用完, 下月自动恢复; 购买加油包可立即继续",
      quota_info: quotaResult.quota_info,
    });
  }

  try {
    // 透传给 dashscope (messages 含 image_url content array 自动支持多模态)
    const upstream = await callUpstreamAI(message.messages, {
      model: UPSTREAM_MODEL,  // A2(boss 9/2): ignore client model, server decides
      max_tokens: _maxTokens, // 服务端封顶 (见上)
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
    // ===== 3) 我方原因导致"这次没产出回复" → 把刚扣的那一条退回去 =====
    //   否则客户每次遇到上游抖动都被白扣一条, 撞墙时还会看到"额度已用完"这种无法理解的提示。
    try { quota.refund(userId, productLine); } catch (_) {}
    if (e.message.includes("all_keys_failed") || e.message.includes("cooling down") || e.message.includes("upstream_timeout")) {
      return res.status(503).json({
        success: false,
        error: e.message,
        // 不把上游原始报错体原样回给客户 (可能含内部信息)
        message: "AI 服务暂时不可用, 本次未消耗额度, 请稍后重试",
      });
    }
    res.status(502).json({
      success: false,
      error: "upstream_error",
      message: "AI 服务暂时不可用, 本次未消耗额度, 请稍后重试",
      detail: String(e.message).slice(0, 120),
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
    // v5.9.25: GLM coding-plan 池状态 (primary=false = 只做备胎不主用, 老板 9/22 晚账单回退)
    glm_pool: {
      total: glmPool.keys.length,
      active: glmPool.keys.filter((k) => k.cooldownUntil <= now).length,
      model: GLM_MODEL,
      primary: GLM_PRIMARY && glmPool.keys.length > 0,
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
  // 2026-11-28 双产品线: payment 侧 creditPackToCloud 显式带 product_line; 缺省 weike 零回退
  const productLine = productLineOf(req);
  const results = user_ids.map((uid) => ({ user_id: uid, bonus: quota.addBonus(uid, amount, productLine) }));
  console.log(`[INTERNAL] quota-bonus amount=${amount} line=${productLine} users=[${user_ids.join(",")}]`);
  res.json({ success: true, results });
});

// ============================================================================
// POST /internal/quota-unseal (v3 老板 2026-11-25 定版): 畅享版日闸自助解封的服务端落点。
//   撞 10,000 条/天 → 客户端弹「安全保护」卡 → 用户点一下 → 客户端经本端点解当日日闸。
//   与 quota-bonus 同鉴权 (环回 + Bearer INTERNAL_TOKEN); 语义与审计见 quota.js unsealDaily:
//   只解当日日闸, 月池 30,000/加油包照旧口径管; 次日自然失效。
//   注意: 这条路径**不经** licenseBlocked 降级闸 —— 即便 auth 侧刚到期, 当日的畅享存量
//   解冻也不该被顺带吞掉 (解冻只影响日闸判定, 月池闸仍在)。
// ============================================================================
app.post("/internal/quota-unseal", (req, res) => {
  if (!loopbackOnly(req, res)) return;
  if (!INTERNAL_TOKEN) {
    return res.status(503).json({ success: false, error: "INTERNAL_TOKEN not configured" });
  }
  const auth = (req.headers.authorization || "").replace(/^Bearer\s+/i, "").trim();
  if (auth !== INTERNAL_TOKEN) {
    return res.status(401).json({ success: false, error: "unauthorized" });
  }
  const { user_id, plan } = req.body || {};
  if (user_id === undefined || user_id === null || user_id === "" || !plan) {
    return res.status(400).json({ success: false, error: "user_id 与 plan 必填" });
  }
  const productLine = productLineOf(req); // 缺省 weike (解封入对应线账本)
  const r = quota.unsealDaily(user_id, String(plan), productLine);
  if (!r.ok) {
    return res.status(400).json({ success: false, error: r.reason || "unseal_rejected" });
  }
  console.log(`[INTERNAL] quota-unseal uid=${user_id} line=${productLine} reason=${r.reason || "unsealed"}`);
  res.json({ success: true, already: r.reason === "already" });
});

// ============================================================================
// POST /internal/gzh/parse-doc (2026-10-01 老板令「知识库文档解析对齐微客AI助手」)
//   网页端控制台没有本地解析能力 (桌面端是 Rust media.rs 本地抽文本), 云端补这条链路:
//   上传文件 → 本端点抽文本 (doc_parse.js) → LLM 提炼 Q&A 条目 → 返回给控制台核对入库。
//   账: **每解析 1 个文件扣 5 条额度** (与桌面端 limits.rs LEARN_COST_MSGS=5 同价,
//   桌面扣本地台账/这里扣云端账 —— 云端才是硬闸, 客户在网页端也享受同一规则)。
//   时序铁律 (同 /api/gzh/chat): 先闸后扣, 生成失败当场退 —— 解析没产出不得白扣。
//   body: { user_id, filename, content_b64, max_entries? } → { success, entries[], parsed:{chars,kind}, quota:{deducted,month_used,monthly} }
// ============================================================================
const PARSE_COST = 5;             // 条/文件 (老板拍板 10/1)
const PARSE_MAX_ENTRIES = 30;     // 单文件最多提炼条数 (控制 LLM 成本; 大表可分成多个文件传)
app.post("/internal/gzh/parse-doc", async (req, res) => {
  if (!loopbackOnly(req, res)) return;
  if (!INTERNAL_TOKEN) {
    return res.status(503).json({ success: false, error: "INTERNAL_TOKEN not configured" });
  }
  const authHeader = (req.headers.authorization || "").replace(/^Bearer\s+/i, "").trim();
  if (authHeader !== INTERNAL_TOKEN) {
    return res.status(401).json({ success: false, error: "unauthorized" });
  }
  const b = req.body || {};
  const uid = (b.user_id === null || b.user_id === undefined) ? NaN : Number(b.user_id);
  if (!Number.isInteger(uid) || uid < 0) {
    return res.status(400).json({ success: false, error: "user_id 必填 (非负整数, 0=自营)" });
  }
  const filename = String(b.filename || "").trim();
  if (!filename || filename.length > 200) {
    return res.status(400).json({ success: false, error: "filename 必填 (≤200 字)" });
  }
  if (typeof b.content_b64 !== "string" || !b.content_b64) {
    return res.status(400).json({ success: false, error: "content_b64 必填 (base64 文件内容)" });
  }
  let buf;
  try {
    buf = Buffer.from(b.content_b64, "base64");
  } catch (_) {
    return res.status(400).json({ success: false, error: "content_b64 不是合法 base64" });
  }
  if (!buf.length) return res.status(400).json({ success: false, error: "文件内容为空" });

  // ===== 1) 先抽文本 (本地纯函数, 失败不扣费) =====
  let doc;
  try {
    doc = docParse.extractDocText(filename, buf);
  } catch (e) {
    return res.status(400).json({ success: false, error: String(e.message).slice(0, 200) });
  }
  if (!doc.text || doc.text.trim().length < 4) {
    return res.status(400).json({
      success: false,
      error: "未能从文件中提取到文字 (可能是纯图片扫描件 — 请改用文字版, 或把票据内容整理成 txt 上传)",
    });
  }
  const text = doc.text.slice(0, 12000);   // 上限: 控制 LLM 输入与费用 (超大文件请拆分)

  // ===== 2) 到期闸 + 扣 5 条 (先闸后扣, 同 /api/gzh/chat 口径) =====
  //   2026-11-28: 桥侧 body 显式带 product_line (缺省 weike 零回退), 档位/账本全按线隔离
  const productLine = productLineOf(req);
  let quotaTaken = false;
  let planActive = null;
  if (uid !== 0) {
    planActive = await getUserPlanActiveByUid(uid, productLine);
    if (licenseBlocked(res, planActive)) {
      console.warn(`[PARSE-DOC] uid=${uid} line=${productLine} 硬停 (reason=${planActive.reason || "inactive"})`);
      return;
    }
    const qr = quota.deduct(uid, planActive.plan, planActive.active, planActive.activatedAt, PARSE_COST, productLine);
    if (!qr.ok) {
      console.warn(`[PARSE-DOC] uid=${uid} REJECT ${qr.reason} (tier=${qr.quota_info?.tier} month=${qr.quota_info?.month_used}/${qr.quota_info?.monthly})`);
      return res.status(429).json({
        success: false,
        error: qr.reason,
        message: `解析知识文件需要 ${PARSE_COST} 条额度, 当前余额不足 — 请在「会员与续费」购买套餐或加油包后重试`,
        quota: qr.quota_info || null,
      });
    }
    quotaTaken = true;
  }

  // ===== 3) LLM 提炼 Q&A (失败当场退还 5 条) =====
  const maxEntries = Math.min(Math.max(parseInt(b.max_entries, 10) || 20, 1), PARSE_MAX_ENTRIES);
  const prompt = [
    {
      role: "system",
      content: "你是知识库整理助手。把用户提供的资料提取成客服问答条目, 严格输出 JSON 数组, 不要任何解释文字。",
    },
    {
      role: "user",
      content:
        `下面是文件《${filename}》的内容。请提取≤${maxEntries}条最可能被客户问到的问答, 输出 JSON 数组:\n` +
        `[{"q":"客户会怎么问","a":"按资料原文口径回答(≤300字)","keywords":"逗号分隔的触发词,可空"}]\n` +
        `要求: q 用客户口吻(如“怎么收费”“能退货吗”); a 忠实于资料, 资料没有的信息绝不编造; 价格/数字必须与资料一致。\n\n=== 文件内容 ===\n` +
        text,
    },
  ];
  try {
    const upstream = await callUpstreamAI(prompt, {
      model: UPSTREAM_MODEL,
      max_tokens: 2048,
      temperature: 0.2,
    });
    const content =
      upstream?.choices?.[0]?.message?.content?.toString() ||
      upstream?.text ||
      upstream?.content || "";
    if (!content) throw new Error("empty_content");
    // 宽容解析: 剥 markdown 围栏 → 取第一个 JSON 数组
    let jsonStr = String(content).trim();
    jsonStr = jsonStr.replace(/^```(?:json)?\s*/i, "").replace(/```\s*$/, "");
    const m = jsonStr.match(/\[[\s\S]*\]/);
    if (!m) throw new Error("模型未输出 JSON 数组: " + jsonStr.slice(0, 120));
    let arr;
    try { arr = JSON.parse(m[0]); } catch (e) { throw new Error("JSON 解析失败: " + String(e.message).slice(0, 80)); }
    if (!Array.isArray(arr)) throw new Error("JSON 不是数组");
    const entries = [];
    for (const it of arr.slice(0, PARSE_MAX_ENTRIES)) {
      const q = String((it && (it.q || it.question)) || "").trim().slice(0, 500);
      const a = String((it && (it.a || it.answer)) || "").trim().slice(0, 2000);
      const keywords = String((it && (it.keywords !== undefined ? it.keywords : it.kw)) || "").trim().slice(0, 500);
      if (q && a) entries.push({ q, a, keywords });
    }
    if (!entries.length) throw new Error("模型未产出有效条目");
    const qInfo = quotaTaken ? quota.peek(uid, planActive.plan, planActive.active, planActive.activatedAt, productLine) : null;
    console.log(`[PARSE-DOC] uid=${uid} line=${productLine} file=${filename} kind=${doc.kind} chars=${doc.text.length} entries=${entries.length} cost=${PARSE_COST}`);
    res.json({
      success: true,
      entries,
      parsed: { chars: doc.text.length, kind: doc.kind, truncated: doc.text.length > 12000 },
      quota: quotaTaken ? { deducted: PARSE_COST, plan: qInfo } : { deducted: 0 },
    });
  } catch (e) {
    // 解析没产出 = 客户没拿到知识 → 5 条必须退回 (与 /api/gzh/chat 失败退款同纪律)
    if (quotaTaken) {
      for (let i = 0; i < PARSE_COST; i++) { try { quota.refund(uid, productLine); } catch (_) {} }
      console.warn(`[PARSE-DOC] uid=${uid} line=${productLine} 失败退款 ${PARSE_COST} 条: ${String(e.message).slice(0, 120)}`);
    }
    console.error(`[PARSE-DOC] uid=${uid} ERROR: ${String(e.message).slice(0, 140)}`);
    res.status(502).json({
      success: false,
      error: "parse_failed",
      message: "文档提炼失败, 本次未消耗额度, 请重试: " + String(e.message).slice(0, 120),
    });
  }
});


// 内部端点 (公众号桥 wechatbot-gzh, P1 9/30): 复用模型池+fallback, 不走 JWT/额度/到期闸。
//   公众号未认证号只有 5 秒被动回复窗口, "先应答后补发"的客服消息接口无权限 →
//   超时控制放在调用方 (桥侧 4.2s abort), 本端点保持薄: 只透传 messages 到上游取 content。
//   这是老板自营渠道的流量, 消耗公司 key 池, 不属于任何客户配额账 → 无 quota.consume/refund。
app.post("/internal/chat", async (req, res) => {
  if (!loopbackOnly(req, res)) return;
  if (!INTERNAL_TOKEN) {
    return res.status(503).json({ success: false, error: "INTERNAL_TOKEN not configured" });
  }
  const auth = (req.headers.authorization || "").replace(/^Bearer\s+/i, "").trim();
  if (auth !== INTERNAL_TOKEN) {
    return res.status(401).json({ success: false, error: "unauthorized" });
  }
  const { messages, max_tokens, temperature } = req.body || {};
  if (!Array.isArray(messages) || messages.length === 0 || messages.length > 60) {
    return res.status(400).json({ success: false, error: "messages[] 必填且 1-60 条" });
  }
  try {
    const upstream = await callUpstreamAI(messages, {
      max_tokens: Math.min(parseInt(max_tokens || "256", 10) || 256, 1024),
      temperature: typeof temperature === "number" ? temperature : 0.7,
    });
    const content =
      upstream?.choices?.[0]?.message?.content?.toString() ||
      upstream?.text ||
      upstream?.content || "";
    if (!content) {
      return res.status(502).json({ success: false, error: "empty_content" });
    }
    res.json({ success: true, content });
  } catch (e) {
    console.warn(`[INTERNAL] chat failed: ${String(e.message).slice(0, 140)}`);
    res.status(503).json({ success: false, error: String(e.message).slice(0, 140) });
  }
});

// ========================================================================
// 公众号模块 P1 (契约 docs/gzh-p1-contract-20260930.md §4/§5, 2026-09-30):
//   闸+账端点家族。桥 (wechatbot-gzh) 是唯一调用方, user_id 由桥的租户关系给出
//   (非客户输入), 因此全部走 internal 三连校验 (环回 + INTERNAL_TOKEN), 不走 JWT。
//   · getUserPlanActiveByUid: 免 JWT 按 uid 查 auth §4 /internal/gzh/license/:uid,
//     与 getUserPlanActive 同缓存 (_userCache, 键加 "u:" 前缀避免与 JWT 路径的
//     原值键冲突)、同 60s TTL、同降级语义 —— 9/15 收敛口径: 查询失败=unknown,
//     只拦"确定 inactive" (licenseGate.shouldHardBlock), 绝不因 auth 抖动停付费客户。
//   · quota_token 台账: quota.js 无逐条流水 (refund=按 uid 盲退), 台账补"哪一次扣费
//     允许退": consume 成功即发票, 桥"送达失败补退" (§7) 凭票退, 一票一用, 幂等。
//   · 纪律: 不新增任何 Status/池类型 (REFUND_PENDING 教训), 不新增 npm 依赖
//     (台账=进程内 Map, 随机=crypto 现有)。全链顺序照抄 /api/ai/chat:
//     校验(400) → 闸(402, 先于 consume) → consume(429) → 上游 → 失败当场 refund。
// ========================================================================

// 取用户档位 (免 JWT 版, 契约 §4→§5)。返回结构与 getUserPlanActive 完全对齐:
//   {plan, active, activatedAt(ms), reason, good, cachedAt} —— good 语义同现链路:
//   auth 查不出来 (reason=query_failed / status=unknown / 非2xx / 网络失败) 一律
//   good=false 降级, 不硬拦也不凭空造付费档位。
async function getUserPlanActiveByUid(uid, productLine = 'weike') {
  const line = productLine === 'wecom' || productLine === 'qianniu' ? productLine : 'weike';
  // 2026-11-28 双产品线: 缓存键按线隔离; wecom/qianniu 走 auth 的 ?product_line= 查证
  const cacheKey = (line === 'weike' ? "u:" : `u:${line}:`) + String(uid);
  const now = Date.now();
  const cached = _userCache.get(cacheKey);
  if (cached && now - cached.cachedAt < 60000) return cached;
  try {
    const r = await axios.get(`${AUTH_URL}/internal/gzh/license/${uid}`,
      { headers: { Authorization: `Bearer ${INTERNAL_TOKEN}`, "X-Product-Line": line }, timeout: 5000, validateStatus: () => true });
    if (r.status >= 200 && r.status < 300 && r.data && typeof r.data === "object") {
      const acct = r.data; // 契约 §4: 顶层四字段 {plan, active, activated_at, reason}
      // auth 把"查库失败"包成 reason:"query_failed" (与 /api/auth/verify 的 account 同源) ——
      //   那同样不是"客户没付费" (getUserPlanActive:455 的三条铁律, 这里一条不能少)。
      const unknown = acct.status === "unknown" || acct.reason === "query_failed";
      if (!unknown) {
        // 账期锚点口径与 verify 路径完全一致: activated_at → ms, 缺失=NaN → 自然月 (v5.8.17)
        const activatedAt = acct.activated_at ? new Date(acct.activated_at).getTime() : NaN;
        const entry = {
          plan: acct.plan || "none",
          active: acct.active === true,
          activatedAt,
          reason: acct.reason || (acct.active === true ? null : "inactive"),
          good: true,
          cachedAt: now,
        };
        if (!Number.isFinite(activatedAt)) {
          console.warn(`[QUOTA] uid=${uid} license.activated_at 缺失/非法 (${acct.activated_at}) → 月池按自然月切`);
        }
        _userCache.set(cacheKey, entry);
        return entry;
      }
      console.warn(`[QUOTA] auth 未能判定 uid=${uid} (reason=${acct.reason}) → 走降级路径`);
    } else {
      console.warn(`[QUOTA] license-by-uid 非 2xx uid=${uid} status=${r.status}`);
    }
  } catch (e) {
    console.warn('[QUOTA] getUserPlanActiveByUid FAIL:', e.message);
  }
  // 降级: 优先沿用上次已知档位 (含账期锚点, 理由同 getUserPlanActive v5.8.17 注释);
  //   无历史则按未激活档兜底 —— 但 good=false, 闸口 (shouldHardBlock) 不据此硬拦。
  const kept = cached
    ? { plan: cached.plan, active: cached.active, activatedAt: cached.activatedAt, good: false, cachedAt: now }
    : { plan: 'none', active: false, activatedAt: NaN, good: false, cachedAt: now };
  if (cached) {
    console.warn(`[QUOTA] uid=${uid} 降级: 沿用上次已知档位 plan=${kept.plan} active=${kept.active}`);
  } else {
    console.warn(`[QUOTA] uid=${uid} 降级: 无历史档位可沿用 → 按未激活档计量 (闸放行, unknown 语义)`);
  }
  _userCache.set(cacheKey, kept);
  return kept;
}

// ── quota_token 台账: token -> {uid, ts, used} (契约 §5) ────────────────────
//   进程内驻留, 重启即丢 —— 可接受: 台账只保护"60s 内的送达补退", 丢了最坏是那条
//   消费不再可退 (与不发票等价), 不会错退/多退, 账不破。
const QUOTA_TOKEN_TTL_MS = 60 * 1000;
const QUOTA_TOKEN_MAX = 5000;
const _gzhTokens = new Map();
// 清理风格照桥 sessions 滑窗 (wechatbot-gzh/server.js:152 getSession):
//   发票时惰性清过期; 仍超上限则按插入序 (最老在前) 驱逐一半 —— 只增不减在这里不允许。
function gzhTokenIssue(uid, productLine = 'weike') {
  const now = Date.now();
  for (const [t, v] of _gzhTokens) if (now - v.ts > QUOTA_TOKEN_TTL_MS) _gzhTokens.delete(t);
  if (_gzhTokens.size > QUOTA_TOKEN_MAX) {
    for (const t of [..._gzhTokens.keys()].slice(0, QUOTA_TOKEN_MAX >> 1)) _gzhTokens.delete(t);
  }
  const token = crypto.randomBytes(8).toString("hex"); // 16 hex 字符, 契约 "<hex16>"
  // 2026-11-28: 票里存产品线 — 补退必须退回消费时那条线的账本
  _gzhTokens.set(token, { uid: String(uid), productLine: productLine === 'wecom' || productLine === 'qianniu' ? productLine : 'weike', ts: now, used: false });
  return token;
}

// 三连 internal 校验: 与 /internal/chat (上方) 逐字同语义 —— 环回 / INTERNAL_TOKEN
//   已配置(503) / Bearer 相等(401)。抽成函数只为这一族四个端点共用, 判定零变化。
function gzhInternalGate(req, res) {
  if (!loopbackOnly(req, res)) return false;
  if (!INTERNAL_TOKEN) {
    res.status(503).json({ success: false, error: "INTERNAL_TOKEN not configured" });
    return false;
  }
  const auth = (req.headers.authorization || "").replace(/^Bearer\s+/i, "").trim();
  if (auth !== INTERNAL_TOKEN) {
    res.status(401).json({ success: false, error: "unauthorized" });
    return false;
  }
  return true;
}

// brain.js 已在上方挂载; 复用其 mtime 缓存读 BRAIN_DIR/corpus.json (契约 §6 "不建第二份")
const { loadCorpus: gzhLoadCorpus } = require("./brain");

// POST /api/gzh/chat —— 桥的唯一带闸带账 AI 入口 (契约 §5)。
//   入参 {user_id, openid, messages[≤64条/≤20000字], max_tokens(封顶1024), temperature}。
//   user_id=0 = 自营号: 免闸免账直调 (与 /internal/chat 语义一致, 公司自担 key 成本)。
//   校验先于扣费 (/api/ai/chat:1167 的教训: 先 consume 再校验, 400 也白扣一条不退)。
app.post("/api/gzh/chat", async (req, res) => {
  if (!gzhInternalGate(req, res)) return;
  const _t0 = Date.now();
  const b = req.body || {};
  // 缺 user_id 绝不能落到 0 (自营免闸免账) —— Number(null)===0 是暗坑, 先行显式判掉
  const uid = (b.user_id === null || b.user_id === undefined) ? NaN : Number(b.user_id);
  if (!Number.isInteger(uid) || uid < 0) {
    return res.status(400).json({ success: false, error: "user_id 必填 (非负整数, 0=自营)" });
  }
  const { messages, max_tokens, temperature } = b;
  if (!Array.isArray(messages) || messages.length === 0) {
    return res.status(400).json({ success: false, error: "messages 必填" });
  }
  if (messages.length > 64) {
    return res.status(400).json({ success: false, error: "messages 过多 (最多 64 条)" });
  }
  const _totalChars = messages.reduce(
    (n, m) => n + (m && typeof m.content === "string" ? m.content.length : 0), 0);
  if (_totalChars > 20000) {
    return res.status(400).json({ success: false, error: "单次请求文本过长 (最多 20000 字)" });
  }
  // 服务端封顶 (基线同 /internal/chat:1361, 默认 256, 上限 1024)
  const _n = parseInt(max_tokens, 10);
  const _maxTokens = Math.min(Number.isFinite(_n) && _n > 0 ? _n : 256, 1024);
  const _temp = typeof temperature === "number" ? temperature : 0.7;

  let quotaTaken = false; // 只有真的发生 consume 才置 true; refund 与发票都只认它
  // 2026-11-28 双产品线: 桥 body/query 显式带 product_line (缺省 weike 零回退) — 档位与账本按线隔离
  const productLine = productLineOf(req);
  if (uid !== 0) {
    // ===== 1) 到期硬闸: 先于 consume (否则每次被拒白扣一条), 形状复用 licenseBlocked =====
    const planActive = await getUserPlanActiveByUid(uid, productLine);
    if (licenseBlocked(res, planActive)) {
      console.warn(`[GZH-CHAT] uid=${uid} 硬停 (reason=${planActive.reason || 'inactive'} plan=${planActive.plan})`);
      return;
    }
    // ===== 2) 额度账: anchor 口径与 /api/ai/chat:1199 逐参一致 (activatedAt, NaN=自然月) =====
    const quotaResult = quota.consume(uid, planActive.plan, planActive.active, planActive.activatedAt, productLine);
    if (!quotaResult.ok) {
      console.warn(`[GZH-CHAT] uid=${uid} REJECT ${quotaResult.reason} (tier=${quotaResult.quota_info.tier} month=${quotaResult.quota_info.month_used}/${quotaResult.quota_info.monthly})`);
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
    quotaTaken = true;
  }

  try {
    const upstream = await callUpstreamAI(messages, {
      model: UPSTREAM_MODEL,  // ignore caller model, server decides (同 /api/ai/chat:1217)
      max_tokens: _maxTokens,
      temperature: _temp,
    });
    const content =
      upstream?.choices?.[0]?.message?.content?.toString() ||
      upstream?.text ||
      upstream?.content ||
      "";
    if (!content) {
      // "没产出回复"与我方失败同论 (先例 /internal/chat:1368 判 empty 即 502):
      //   有 consume 就当场退, 且不发票 (无回复可谈"送达失败")。
      if (quotaTaken) { try { quota.refund(uid, productLine); } catch (_) {} }
      console.warn(`[GZH-CHAT] uid=${uid} empty_content cost=${Date.now() - _t0}ms`);
      return res.status(502).json({ success: false, error: "empty_content" });
    }
    // ===== 3) 成功: 消费发生时发票 (桥凭票做"送达失败补退", 契约 §7; 票里存线 → 补退同线) =====
    const quota_token = quotaTaken ? gzhTokenIssue(uid, productLine) : null;
    console.log(
      `[GZH-CHAT] uid=${uid} cost=${Date.now() - _t0}ms len=${content.length} msgs=${messages.length} tok=${quota_token ? 1 : 0}`
    ); // openid 不打 (租户侧身份, 桥已打码, 这里最小暴露)
    res.json({ success: true, content, quota_token });
  } catch (e) {
    console.error(`[GZH-CHAT] uid=${uid} ERROR: ${String(e.message).slice(0, 140)}`);
    // ===== 4) 我方原因导致"这次没产出回复" → 当场把刚扣的那一条退回去 =====
    //   与 /api/ai/chat:1251 同构 (同一把 quota.refund, 同样吞异常不掩盖错误响应)。
    if (quotaTaken) { try { quota.refund(uid, productLine); } catch (_) {} }
    if (e.message.includes("all_keys_failed") || e.message.includes("cooling down") || e.message.includes("upstream_timeout")) {
      return res.status(503).json({
        success: false,
        error: e.message,
        message: "AI 服务暂时不可用, 本次未消耗额度, 请稍后重试",
      });
    }
    res.status(502).json({
      success: false,
      error: "upstream_error",
      message: "AI 服务暂时不可用, 本次未消耗额度, 请稍后重试",
      detail: String(e.message).slice(0, 120),
    });
  }
});

// POST /api/gzh/refund —— 送达失败补退 (契约 §5): 幂等。
//   命中且未过期且未用 → quota.refund(uid) → 标 used (票作废); 重复/过期/陌生票一律
//   refunded:false 且不报错 (桥只管尽力补退, 不该因二次退款吃 4xx 再重试)。**不新增 Status**。
app.post("/api/gzh/refund", (req, res) => {
  if (!gzhInternalGate(req, res)) return;
  const token = typeof (req.body || {}).quota_token === "string" ? (req.body || {}).quota_token : "";
  const rec = token ? _gzhTokens.get(token) : null;
  const now = Date.now();
  if (!rec || rec.used || now - rec.ts > QUOTA_TOKEN_TTL_MS) {
    return res.json({ success: true, refunded: false });
  }
  rec.used = true; // 先作废再退: 即便 refund 抛错/返回 false, 这张票也绝不二次放行
  let didRefund = false;
  // 2026-11-28: 票里存了消费时的产品线 — 补退退回同一条线账本 (绝不退到另一条线)
  const recLine = rec.productLine === 'wecom' || rec.productLine === 'qianniu' ? rec.productLine : 'weike';
  try { didRefund = quota.refund(rec.uid, recLine) === true; } catch (e) { console.warn(`[GZH-REFUND] quota.refund FAIL: ${e.message}`); }
  console.log(`[GZH-REFUND] uid=${rec.uid} line=${recLine} token=${token.slice(0, 4)}.. refunded=${didRefund} age=${now - rec.ts}ms`);
  res.json({ success: true, refunded: didRefund });
});

// GET /internal/gzh/corpus-names —— 行业包清单 (契约 §5; auth §3 /api/gzh/industries
//   透传本端点并要求"顶层就是数组", 勿包 {success,data})。数据源 = brain corpus.json packs。
app.get("/internal/gzh/corpus-names", (req, res) => {
  if (!gzhInternalGate(req, res)) return;
  const c = gzhLoadCorpus();
  if (!c) return res.status(500).json({ success: false, error: "brain_corpus_missing" });
  const packs = c.packs || {};
  res.json(Object.keys(packs).map((k) => {
    const p = packs[k] || {};
    return { industry: k, name: p.name || k, entries: Array.isArray(p.entries) ? p.entries.length : 0 };
  }));
});

// GET /internal/gzh/corpus?pack=&v= —— 单包下发 (桥 PACK 拉取, 读 j.entries)。
//   白名单 = packs 的键本身 (无路径注入面); ?v= 与 corpus.version 同值 → unchanged (同 brain.js:330)。
app.get("/internal/gzh/corpus", (req, res) => {
  if (!gzhInternalGate(req, res)) return;
  const c = gzhLoadCorpus();
  if (!c) return res.status(500).json({ success: false, error: "brain_corpus_missing" });
  const packName = String((req.query && req.query.pack) || "");
  const pack = (c.packs || {})[packName];
  if (!pack || typeof pack !== "object") {
    return res.status(400).json({ success: false, error: "pack 不存在", available: Object.keys(c.packs || {}) });
  }
  const wantV = parseInt(req.query.v, 10);
  if (Number.isFinite(wantV) && wantV === c.version) {
    return res.json({ success: true, version: c.version, unchanged: true });
  }
  res.json({ success: true, version: c.version, ...pack });
});


// ══════════════════════════════════════════════════════════════════════════════
// 天气查询 (高德 Web 服务 API) — POST /api/weather/query
//   老板 2026-09-17 拍板: ①高德 key 放云端 (不外泄客户端) ②专业版/无限版专属
//   ③设置页填"所在城市" ④让 AI 掌握真实世界信息 (时间+天气) 更拟人
//
// 设计要点 (与 /api/express/query 同构, 不另起炉灶):
//   - key 只在这里读, 客户端拿不到; 改 key 不用出包
//   - 纵深防御: 客户端有一道本地门禁, 这里再判一次 (防旧包/改包绕过白嫖)
//   - 600s 内存缓存: 同一城市同一时间词 10 分钟内复用, 省高德免费额度
//   - 返回**可直接播报的中文短句** (不走 LLM): 省延迟 + 避免 LLM 编造天气
//   - 失败一律返 success:false + 人话 message, 客户端静默跳过 (永不因为查天气丢回复)
// ══════════════════════════════════════════════════════════════════════════════
const AMAP_BASE = "https://restapi.amap.com";
const WEATHER_CACHE_TTL = 600 * 1000; // 10 分钟
const _weatherCache = new Map();
if (typeof globalThis.__weatherCacheClean === "undefined") {
  globalThis.__weatherCacheClean = setInterval(() => {
    const now = Date.now();
    for (const [k, v] of _weatherCache) if (now - v.at > WEATHER_CACHE_TTL) _weatherCache.delete(k);
  }, 5 * 60 * 1000);
  if (globalThis.__weatherCacheClean.unref) globalThis.__weatherCacheClean.unref();
}

const WEEK_MAP = { 1: "周一", 2: "周二", 3: "周三", 4: "周四", 5: "周五", 6: "周六", 7: "周日" };
const DAY_NAMES = ["今天", "明天", "后天", "大后天"];

//城市名清洗: 只留中英文/数字与"市县区", 防注入也防高德 400
function sanitizeCity(s) {
  const t = String(s || "").trim();
  if (!t) return "";
  // 允许 中文/英文/数字/空格, 去掉其余符号 (高德接受 "北京"/"北京市"/"杭州")
  const cleaned = t.replace(/[^\u4e00-\u9fa5A-Za-z0-9\s]/g, "").trim();
  if (cleaned.length < 2 || cleaned.length > 20) return "";
  return cleaned;
}

async function amapGet(path, params) {
  const key = process.env.AMAP_API_KEY;
  if (!key) return { __nokey: true };
  const qs = new URLSearchParams({ key, ...params }).toString();
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 8000); // 8s 硬超时, 绝不拖住回复链路
  try {
    const r = await fetch(`${AMAP_BASE}${path}?${qs}`, { signal: ctrl.signal });
    if (!r.ok) return { __http: r.status };
    const j = await r.json();
    if (String(j.status) !== "1") return { __api: j.info || j.infocode || "unknown" };
    return j;
  } catch (e) {
    return { __net: e.name === "AbortError" ? "timeout" : String(e.name || e) };
  } finally {
    clearTimeout(timer);
  }
}

app.post("/api/weather/query", authMiddleware, rateLimit, async (req, res) => {
  try {
    const cityRaw = (req.body || {}).city;
    const offset = Number.isInteger((req.body || {}).offset) ? (req.body || {}).offset : 0;

    const city = sanitizeCity(cityRaw);
    if (!city) {
      return res.status(400).json({ success: false, error: "city_required", message: "请先设置所在城市" });
    }
    if (offset < 0 || offset > 3) {
      return res.status(400).json({ success: false, error: "offset_range", message: "offset 需在 0-3" });
    }

    // 纵深防御: 专业版门禁 (老板 9/17 拍板, 与语音/快递同档)
    const _tk = (req.headers.authorization || "").replace(/^Bearer\s+/i, "").trim();
    const _pa = await getUserPlanActive(req.user.user_id, _tk, productLineOf(req)); // 按线查证 (缺省 weike)
    // R2-P1-C2 (二轮审计 9/29): 到期硬停与 chat/tts/express 同口径 (402 + license_expired)。
    if (licenseGate.shouldHardBlock(_pa)) {
      const r = licenseGate.hardBlockReason(_pa);
      return res.status(402).json({ success: false, error: "license_expired", license_expired: true, reason: r.reason, message: r.message });
    }
    const _plan = String(_pa.plan || "std").toLowerCase();
    if (!_plan.includes("unl") && !_plan.includes("pro")) {
      console.warn(`[WEATHER] plan_gated user=${req.user.user_id} plan=${_plan} city=${city}`);
      return res
        .status(403)
        .json({ success: false, error: "weather_plan_required", message: "天气查询为专业版功能" });
    }

    const ck = `${city}|${offset}`;
    const hit = _weatherCache.get(ck);
    if (hit && Date.now() - hit.at < WEATHER_CACHE_TTL) {
      return res.json({ success: true, text: hit.text, city, offset, cached: true });
    }

    let text = "";
    if (offset === 0) {
      // 实况
      const d = await amapGet("/v3/weather/weatherInfo", { city, extensions: "base" });
      if (d.__nokey) return res.status(503).json({ success: false, error: "weather_not_configured", message: "天气查询未开通" });
      if (d.__net) return res.status(504).json({ success: false, error: "weather_network", message: "天气服务连接失败" });
      if (d.__http || d.__api) return res.status(502).json({ success: false, error: "weather_api", message: "天气服务返回异常" });
      const lv = (d.lives || [])[0];
      if (!lv) return res.status(404).json({ success: false, error: "city_not_found", message: `没查到${city}的天气` });
      text = `${lv.city}现在${lv.weather}，气温${lv.temperature}度，${lv.winddirection}风${lv.windpower}级，湿度${lv.humidity}%。`;
    } else {
      // 预报 (1=明天 2=后天 3=大后天)
      const d = await amapGet("/v3/weather/weatherInfo", { city, extensions: "all" });
      if (d.__nokey) return res.status(503).json({ success: false, error: "weather_not_configured", message: "天气查询未开通" });
      if (d.__net) return res.status(504).json({ success: false, error: "weather_network", message: "天气服务连接失败" });
      if (d.__http || d.__api) return res.status(502).json({ success: false, error: "weather_api", message: "天气服务返回异常" });
      const casts = ((d.forecasts || [])[0] || {}).casts || [];
      if (casts.length <= offset) {
        return res.status(404).json({ success: false, error: "no_forecast", message: `${city}暂不支持查那么远` });
      }
      const c = casts[offset];
      const wd = WEEK_MAP[c.week] || "";
      const dn = DAY_NAMES[offset] || c.date;
      text = `${city}${dn}（${wd}，${c.date}）${c.dayweather}，白天${c.daytemp}度、夜间${c.nighttemp}度，${c.daywind}风${c.daypower}级。`;
    }

    _weatherCache.set(ck, { text, at: Date.now() });
    if (_weatherCache.size > 500) _weatherCache.clear(); // 防无界增长
    res.json({ success: true, text, city, offset, cached: false });
  } catch (e) {
    console.error("[WEATHER] unhandled:", e);
    res.status(500).json({ success: false, error: "internal", message: "天气查询出错" });
  }
});


// 全局错误处理 (终审 9/22 挪位: 原在 1185 行, 天气等其后注册的路由不受它保护 → 挪到所有路由之后)
// v5.8.10: 参数名不能叫 err —— 它会遮蔽模块级响应助手 err(), 于是 err(500, ...) 变成
//   "把 Error 对象当函数调", TypeError 覆盖真实错误 (Express 退回默认处理器)。
app.use((e, req, res, next) => {
  console.error("[UNHANDLED]", e);
  res.status(500).json({ code: 500, message: "internal error" });
});

// 终审 9/22: async 路由漏 try/catch 的进程级兜底 — Express 4 接不住 async 抛错,
//   新版 Node 对 unhandledRejection 默认直接结束进程 (整条大脑下线 5-10s)。
//   rejection 记日志不退出 (请求级失败不该拖垮进程); uncaughtException 状态不可信 →
//   记日志 + exit(1) 让 systemd 5s 拉回 (ExecStartPre 已保证端口让位, 不会撞 EADDRINUSE)。
process.on("unhandledRejection", (reason) => {
  console.error("[UNHANDLED-REJECTION]", reason);
});
process.on("uncaughtException", (e) => {
  console.error("[UNCAUGHT]", e);
  process.exit(1);
});

app.listen(PORT, "127.0.0.1", () => {
  console.log(
    `[WECHATBOT-AI] listening on 0.0.0.0:${PORT} (qwen3.7-flash pool: ${keyPool.keys.length} keys)`
  );
});
