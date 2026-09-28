// agent.js — 渠道代理(激活码进货)纯逻辑 (老板 9/28 拍板: 激活码只对李攀一人开放)
// 单独成文件为了可单测 (server.js require 即连 MySQL + 监听端口, 测不了)。
//
// 业务规则 (老板 9/28 定):
//   - 零售照旧: 官网下载 → 客户端内微信扫码, 渠道价只在采购页出现
//   - 拿货价锚点: 标准月卡 ¥68 → ¥15 (2.2 折), 其余按同一比例 5 元向下取整
//   - 采购页按 手机号白名单 (AGENT_ALLOWLIST env) 开放, JWT 里带 phone claim
//   - 发码时机 = 虎皮椒回调确认到账后现生成 (不预生成码池, 无库存可泄露)
//   - 加油包 pack700 / trial 不发卡 (与 referral-admin.js PLAN_IDS 同口径)

const crypto = require("crypto");

// ========================================================================
// 拿货价目 (老板 9/28 拍板, 与零售 PLANS 一一对应; 纯比例=15/68≈22.06%)
// ========================================================================
const AGENT_PRICES = {
  std_monthly:   15,
  std_quarterly: 35,
  std_yearly:    90,
  pro_monthly:   50,
  pro_quarterly: 125,
  pro_yearly:    315,
  unl_monthly:   105,
  unl_quarterly: 260,
  unl_yearly:    655,
};

const QTY_MIN = 1;
const QTY_MAX = 200; // 单笔采购上限 (超了分单, 防手滑 0 多打一个)

// 启动期一致性闸: PLANS 改名/删档时立刻炸出来, 不然回调发码会发不存在的套餐
function assertPricesConsistent(PLANS) {
  const bad = Object.keys(AGENT_PRICES).filter((id) => !PLANS[id]);
  if (bad.length > 0) {
    throw new Error(`AGENT_PRICES 里有 PLANS 不存在的套餐: ${bad.join(", ")} (PLANS 改名后必须同步)`);
  }
}

// ========================================================================
// 白名单: AGENT_ALLOWLIST="手机号:代号,手机号2:代号2" (只存 ECS .env, 严禁进仓库)
// ========================================================================
function parseAllowlist(raw) {
  const map = new Map();
  for (const seg of String(raw || "").split(",")) {
    const s = seg.trim();
    if (!s) continue;
    const idx = s.indexOf(":");
    if (idx <= 0) continue; // 畸形段跳过不炸 (env 里手滑不该打挂支付服务)
    const phone = s.slice(0, idx).trim();
    const tag = s.slice(idx + 1).trim() || "agent";
    if (phone) map.set(phone, tag);
  }
  return map;
}

function resolveAgent(phone, allowlistRaw) {
  if (!phone) return null;
  return parseAllowlist(allowlistRaw).get(String(phone).trim()) || null;
}

// ========================================================================
// 金额: 单价×数量, 数量硬校验; 非法套餐/数量返回 null (调用方转 400)
// ========================================================================
function round2(x) {
  return Math.round(x * 100) / 100;
}

function calcAmount(plan, qty) {
  const unit = AGENT_PRICES[plan];
  if (!unit) return null;
  // 只收 JSON number 整数: "5"/2.5 一律拒 — 2.5 抹成 2 就是收 2 张的钱, 钱数上不做容错
  if (typeof qty !== "number" || !Number.isInteger(qty) || qty < QTY_MIN || qty > QTY_MAX) return null;
  return { unit, qty, amount: round2(unit * qty) };
}

// 采购页价目视图 (零售价 + 拿货价并排, 页面自己决定给谁看什么 — 本接口只对白名单开放)
function listSkus(PLANS) {
  return Object.keys(AGENT_PRICES).map((id) => {
    const p = PLANS[id];
    return {
      id,
      tier: p.tier,
      label: p.label,
      retail: p.price,
      agent_price: AGENT_PRICES[id],
      days: p.days,
      quota: p.quota,
    };
  });
}

// ========================================================================
// 发码: 与 referral-admin.js gen-codes 同字母表同格式 (16 位, 去 0/O/1/I)
// ========================================================================
const CODE_ALPHABET = "23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const CODE_LEN = 16;

function mintCode() {
  const cs = crypto.randomBytes(CODE_LEN);
  let s = "";
  for (let i = 0; i < CODE_LEN; i++) s += CODE_ALPHABET[cs[i] % CODE_ALPHABET.length];
  return s; // 入库不带分隔符
}

// 一批 qty 个, 批内去重 (撞库唯一键的概率≈0, 但批内重复是真实风险)
function mintCodes(qty) {
  const set = new Set();
  while (set.size < qty) set.add(mintCode());
  return [...set];
}

const fmtCode = (c) => String(c).replace(/^(.{4})(.{4})(.{4})(.{4})$/, "$1-$2-$3-$4");

// 采购单号: AGENT-YYYYMMDDHHMMSS-6hex (与零售 WAI- 前缀区分, 回调按前缀分流)
function newAgentTradeNo(now = new Date()) {
  const pad = (n) => String(n).padStart(2, "0");
  const ts = `${now.getUTCFullYear()}${pad(now.getUTCMonth() + 1)}${pad(now.getUTCDate())}${pad(now.getUTCHours())}${pad(now.getUTCMinutes())}${pad(now.getUTCSeconds())}`;
  return `AGENT-${ts}-${crypto.randomBytes(3).toString("hex")}`;
}

module.exports = {
  AGENT_PRICES,
  QTY_MIN,
  QTY_MAX,
  CODE_ALPHABET,
  CODE_LEN,
  assertPricesConsistent,
  parseAllowlist,
  resolveAgent,
  round2,
  calcAmount,
  listSkus,
  mintCode,
  mintCodes,
  fmtCode,
  newAgentTradeNo,
};
