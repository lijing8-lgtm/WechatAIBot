// /opt/wechatbot-ai/src/quota.js — A38 发布安全: 按 user 月度 token 限额 (与客户端 limits.rs 四档对齐)
//   不引入 mysql 依赖, 用进程内 Map + 周期 fsync 文件持久化 (防重启丢计数)
//   重启时从 quota_state.json 恢复, 内存不够用 redis 替换

const fs = require('fs');
const path = require('path');

const STATE_PATH = process.env.QUOTA_STATE_PATH || '/opt/wechatbot-ai/data/quota_state.json';

function ensureDir(p) {
  const dir = path.dirname(p);
  if (!fs.existsSync(dir)) fs.mkdirSync(dir, { recursive: true });
}

// 客户端四档 (与 src-tauri/src/limits.rs 对齐, 改价/改额度只动这里)
//   月池(条) = 30 天累计回复条数 (按 1 条≈128 out + 200 in = 328 token 估算 token)
//   简化为按条计: 1 条调用 = 1 quota
const TIER_QUOTAS = {
  trial:   { monthly: 500,  daily: 150, tier_name: '体验版' },
  std:     { monthly: 2800, daily: null, tier_name: '标准版' },
  pro:     { monthly: 12000, daily: null, tier_name: '专业版' },
  unl:     { monthly: Infinity, daily: 2000, tier_name: '无限版' },
  // 兜底 (无 license 或 active=false) → 等同 trial, 防被未付费用户刷
  none:    { monthly: 500, daily: 150, tier_name: '未激活' },
};

function monthKey(d = new Date()) {
  return `${d.getUTCFullYear()}-${String(d.getUTCMonth() + 1).padStart(2, '0')}`;
}
function dayKey(d = new Date()) {
  return `${monthKey(d)}-${String(d.getUTCDate()).padStart(2, '0')}`;
}

// user_id -> { plan, active, month_used, month_key, day_used, day_key, updated_at }
const state = new Map();

function load() {
  try {
    ensureDir(STATE_PATH);
    if (!fs.existsSync(STATE_PATH)) return;
    const raw = JSON.parse(fs.readFileSync(STATE_PATH, 'utf8'));
    for (const [uid, entry] of Object.entries(raw)) {
      state.set(parseInt(uid), entry);
    }
    console.log(`[QUOTA] loaded ${state.size} users from ${STATE_PATH}`);
  } catch (e) {
    console.error('[QUOTA] load FAIL:', e.message);
  }
}

let saveTimer = null;
function scheduleSave() {
  if (saveTimer) return;
  saveTimer = setTimeout(() => {
    saveTimer = null;
    try {
      const obj = {};
      for (const [uid, entry] of state.entries()) obj[uid] = entry;
      fs.writeFileSync(STATE_PATH, JSON.stringify(obj, null, 2));
    } catch (e) {
      console.error('[QUOTA] save FAIL:', e.message);
    }
  }, 2000);
}

function normalize(plan) {
  if (!plan) return 'none';
  const p = plan.toLowerCase();
  if (p.includes('unl')) return 'unl';
  if (p.includes('pro')) return 'pro';
  if (p.includes('trial')) return 'trial';
  if (p.includes('std') || p.includes('monthly') || p.includes('quarterly') || p.includes('yearly')) return 'std';
  return 'std';
}

// 检查 + 占用一条 quota; 返回 {ok, reason, quota_info}
//   reason=null=放行; reason='quota_monthly'/'quota_daily'=撞墙
function consume(userId, plan, active) {
  const effectivePlan = (active === false) ? 'none' : normalize(plan);
  const tier = TIER_QUOTAS[effectivePlan] || TIER_QUOTAS.none;
  const now = new Date();
  const mk = monthKey(now);
  const dk = dayKey(now);
  let entry = state.get(userId);
  if (!entry) {
    entry = { plan: effectivePlan, active: active !== false, month_used: 0, month_key: mk, day_used: 0, day_key: dk, updated_at: 0 };
    state.set(userId, entry);
  } else {
    if (entry.month_key !== mk) { entry.month_key = mk; entry.month_used = 0; }
    if (entry.day_key !== dk) { entry.day_key = dk; entry.day_used = 0; }
    entry.plan = effectivePlan;
    entry.active = active !== false;
  }
  // 日闸
  if (tier.daily != null && entry.day_used >= tier.daily) {
    return { ok: false, reason: 'quota_daily', quota_info: { tier: tier.tier_name, daily: tier.daily, day_used: entry.day_used } };
  }
  // 月闸 (无限版 Infinity 不会触发)
  if (tier.monthly != null && entry.month_used >= tier.monthly) {
    return { ok: false, reason: 'quota_monthly', quota_info: { tier: tier.tier_name, monthly: tier.monthly, month_used: entry.month_used } };
  }
  entry.month_used += 1;
  entry.day_used += 1;
  entry.updated_at = now.getTime();
  scheduleSave();
  return { ok: true, reason: null, quota_info: { tier: tier.tier_name, monthly: tier.monthly, month_used: entry.month_used, daily: tier.daily, day_used: entry.day_used } };
}

// 检查 (不消耗) — 用于前端 GET /quota 状态展示
function peek(userId, plan, active) {
  const effectivePlan = (active === false) ? 'none' : normalize(plan);
  const tier = TIER_QUOTAS[effectivePlan] || TIER_QUOTAS.none;
  let entry = state.get(userId);
  if (!entry) return { tier: tier.tier_name, monthly: tier.monthly, month_used: 0, daily: tier.daily, day_used: 0 };
  if (entry.month_key !== monthKey()) { entry.month_used = 0; entry.month_key = monthKey(); }
  if (entry.day_key !== dayKey()) { entry.day_used = 0; entry.day_key = dayKey(); }
  return { tier: tier.tier_name, monthly: tier.monthly, month_used: entry.month_used, daily: tier.daily, day_used: entry.day_used };
}

load();
// 每 30s 强制刷盘 (防止定时器丢失导致状态丢)
setInterval(scheduleSave, 30000);

module.exports = { consume, peek, normalize, TIER_QUOTAS };