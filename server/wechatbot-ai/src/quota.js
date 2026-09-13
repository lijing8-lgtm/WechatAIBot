// /opt/wechatbot-ai/src/quota.js — 按 user 月度回复条数限额 (与客户端 limits.rs 四档对齐)
//   持久化策略 (v5.8.10 重写): 内存 Map + 防抖落盘 + 临时文件 fsync 后改名 (原子) + .bak 兜底
//   ⚠ 旧实现是 `fs.writeFileSync(STATE_PATH, JSON.stringify(...))` 原地覆盖:
//     进程被杀/磁盘满时可能留下半截 JSON, 而 load() 解析失败只打一行日志就当"全新状态"继续跑 →
//     重启后**所有付费客户的月计数归零** = 全员白拿一个整月额度, 且没人会立刻发现。
//     现在: 坏文件先试 .bak; 都不行则保留现场并大声报错 (并置 degraded 供 /health 暴露), 绝不静默清零。

const fs = require('fs');
const path = require('path');

const STATE_PATH = process.env.QUOTA_STATE_PATH || '/opt/wechatbot-ai/data/quota_state.json';

function ensureDir(p) {
  const dir = path.dirname(p);
  if (!fs.existsSync(dir)) fs.mkdirSync(dir, { recursive: true });
}

// 客户端四档 (与 src-tauri/src/limits.rs 对齐, 改价/改额度只动这里)
//   月池(条) = 一个月内可用回复条数; 1 条调用 = 1 quota
const TIER_QUOTAS = {
  trial:   { monthly: 500,    daily: 150,  tier_name: '体验版' },
  std:     { monthly: 2800,   daily: null, tier_name: '标准版' },
  pro:     { monthly: 12000,  daily: null, tier_name: '专业版' },
  unl:     { monthly: Infinity, daily: 2000, tier_name: '无限版' },
  // 兜底 (无 license / active=false / 认不出的档位) → 等同 trial, 防被未付费用户刷
  none:    { monthly: 500,    daily: 150,  tier_name: '未激活' },
};

// 账期一律按北京时间切 (老板与客户都在国内)。
//   旧码用 getUTCMonth/getUTCDate → 中国客户界面写着"明日 0 点刷新", 实际次日早上 8 点才刷。
const TZ_OFFSET_MS = 8 * 60 * 60 * 1000;
function bj(d = new Date()) {
  return new Date(d.getTime() + TZ_OFFSET_MS);
}
function monthKey(d = new Date()) {
  const t = bj(d);
  return `${t.getUTCFullYear()}-${String(t.getUTCMonth() + 1).padStart(2, '0')}`;
}
function dayKey(d = new Date()) {
  const t = bj(d);
  return `${monthKey(d)}-${String(t.getUTCDate()).padStart(2, '0')}`;
}

// uid(String) -> { plan, active, month_used, month_key, day_used, day_key, bonus, updated_at }
const state = new Map();

// 状态文件不可用时置位, /health 会暴露 (运维可见, 不静默)
let DEGRADED = false;
function isDegraded() {
  return DEGRADED;
}
function degradedReason() {
  return DEGRADED ? 'quota_state_unreadable' : null;
}

function load() {
  ensureDir(STATE_PATH);
  if (!fs.existsSync(STATE_PATH)) return;
  let raw = null;
  try {
    raw = JSON.parse(fs.readFileSync(STATE_PATH, 'utf8'));
  } catch (e) {
    console.error(`[QUOTA] 主状态文件解析失败: ${e.message} → 尝试 .bak`);
    try {
      raw = JSON.parse(fs.readFileSync(STATE_PATH + '.bak', 'utf8'));
      console.error('[QUOTA] 已从 .bak 恢复 (最多丢失最后一次落盘之间的计数)');
    } catch (e2) {
      // 绝不静默当成空状态: 那等于给所有付费客户重置一整个月额度。
      DEGRADED = true;
      const keep = `${STATE_PATH}.corrupt.${Date.now()}`;
      try { fs.copyFileSync(STATE_PATH, keep); } catch (_) {}
      console.error('============================================================');
      console.error('[QUOTA] FATAL: 主状态与 .bak 都无法解析。');
      console.error(`[QUOTA] 现场已保留: ${keep}`);
      console.error('[QUOTA] 当前以"空计数"继续运行 (服务不中断), 但**所有用户的月计数已丢失**。');
      console.error('[QUOTA] 请立刻人工恢复该文件; /health 会返回 degraded 标记。');
      console.error('============================================================');
      return;
    }
  }
  let dropped = 0;
  for (const [uid, entry] of Object.entries(raw || {})) {
    if (!entry || typeof entry !== 'object') { dropped++; continue; }
    const mu = Number(entry.month_used);
    const du = Number(entry.day_used);
    const bo = Number(entry.bonus);
    // 统一用 String(uid) 作为键。
    //   旧实现写入用原值(可能是 number)、load 用 parseInt → 类型不一致时重启后全部 get 不到, 等于清零。
    state.set(String(uid), {
      plan: typeof entry.plan === 'string' ? entry.plan : 'none',
      active: entry.active !== false,
      month_used: Number.isFinite(mu) && mu >= 0 ? mu : 0,
      month_key: typeof entry.month_key === 'string' ? entry.month_key : monthKey(),
      day_used: Number.isFinite(du) && du >= 0 ? du : 0,
      day_key: typeof entry.day_key === 'string' ? entry.day_key : dayKey(),
      bonus: Number.isFinite(bo) && bo >= 0 ? bo : 0,
      updated_at: Number(entry.updated_at) || 0,
    });
  }
  console.log(`[QUOTA] loaded ${state.size} users from ${STATE_PATH}${dropped ? ` (跳过 ${dropped} 条脏数据)` : ''}`);
}

// 原子落盘: 写临时文件 → fsync → (备份旧文件) → rename 顶替。
//   rename 在同一分区上是原子的 → 任何时刻 STATE_PATH 要么旧内容要么新内容, 不会是半截。
function persistNow() {
  try {
    ensureDir(STATE_PATH);
    const obj = {};
    for (const [uid, entry] of state.entries()) obj[uid] = entry;
    const tmp = `${STATE_PATH}.tmp`;
    const fd = fs.openSync(tmp, 'w', 0o600); // 含每用户用量, 不当公开文件
    fs.writeSync(fd, JSON.stringify(obj));
    fs.fsyncSync(fd);
    fs.closeSync(fd);
    try { fs.copyFileSync(STATE_PATH, `${STATE_PATH}.bak`); } catch (_) { /* 首次无旧文件 */ }
    fs.renameSync(tmp, STATE_PATH);
    DEGRADED = false;
  } catch (e) {
    console.error('[QUOTA] save FAIL:', e.message);
  }
}

let saveTimer = null;
function scheduleSave() {
  if (saveTimer) return;
  saveTimer = setTimeout(() => {
    saveTimer = null;
    pruneStale();
    persistNow();
  }, 2000);
}

// 老记录清理: 只删"账期已翻过去 3 个月以上"的行 —— 那些行的月计数本来会在下次访问时归零,
//   删掉不损失语义, 但能阻止 Map 随用户数无限增长 (3.4GB 小机器上的 OOM 隐患)。
function pruneStale() {
  const cutoffKey = monthKey(new Date(Date.now() - 92 * 86400000));
  let removed = 0;
  for (const [uid, entry] of state.entries()) {
    if (typeof entry.month_key === 'string' && entry.month_key < cutoffKey) {
      state.delete(uid);
      removed++;
    }
  }
  if (removed > 0) console.log(`[QUOTA] prune ${removed} 条过期账期记录 (cutoff<${cutoffKey})`);
}

function normalize(plan) {
  if (!plan) return 'none';
  const p = String(plan).toLowerCase();
  if (p.includes('unl')) return 'unl';
  if (p.includes('pro')) return 'pro';
  if (p.includes('trial')) return 'trial';
  if (p.includes('std') || p.includes('monthly') || p.includes('quarterly') || p.includes('yearly')) return 'std';
  // 认不出的档位一律按"未激活"计 (旧码回退 'std' = 给陌生档位 2800 条, 偏宽松)
  console.warn(`[QUOTA] 未知档位 plan="${plan}" → 按未激活(500/月)处理`);
  return 'none';
}

function buildEntry(effectivePlan, active, now) {
  return {
    plan: effectivePlan,
    active: active !== false,
    month_used: 0,
    month_key: monthKey(now),
    day_used: 0,
    day_key: dayKey(now),
    bonus: 0,
    updated_at: 0,
  };
}

// 对齐到当前账期 (跨月/跨日归零; 加油包当月有效 → 跨月清零) + 脏字段自愈
function rollover(entry, effPlan, active, now) {
  const mk = monthKey(now);
  const dk = dayKey(now);
  if (entry.month_key !== mk) {
    entry.month_key = mk;
    entry.month_used = 0;
    entry.bonus = 0;
  }
  if (entry.day_key !== dk) {
    entry.day_key = dk;
    entry.day_used = 0;
  }
  if (!Number.isFinite(entry.month_used) || entry.month_used < 0) entry.month_used = 0;
  if (!Number.isFinite(entry.day_used) || entry.day_used < 0) entry.day_used = 0;
  if (!Number.isFinite(entry.bonus) || entry.bonus < 0) entry.bonus = 0;
  entry.plan = effPlan;
  entry.active = active !== false;
}

function effectiveMonthly(tier, entry) {
  // 加油包 (bonus) 抬高月池上限; 只影响月池, 不动日池
  return tier.monthly === Infinity ? Infinity : tier.monthly + (entry.bonus || 0);
}

function quotaInfo(tier, entry) {
  const monthly = effectiveMonthly(tier, entry);
  return {
    tier: tier.tier_name,
    monthly: monthly === Infinity ? null : monthly, // null = 不限 (JSON 表达不了 Infinity)
    month_used: entry.month_used,
    daily: tier.daily,
    day_used: entry.day_used,
    bonus: entry.bonus || 0,
  };
}

// 检查 + 占用一条 quota; 返回 {ok, reason, quota_info}
//   reason=null=放行; 'quota_monthly'/'quota_daily'=撞墙
function consume(userId, plan, active) {
  const uid = String(userId);
  const effectivePlan = (active === false) ? 'none' : normalize(plan);
  const tier = TIER_QUOTAS[effectivePlan] || TIER_QUOTAS.none;
  const now = new Date();
  let entry = state.get(uid);
  if (!entry) {
    entry = buildEntry(effectivePlan, active, now);
    state.set(uid, entry);
  } else {
    rollover(entry, effectivePlan, active, now);
  }
  // 日闸
  if (tier.daily != null && entry.day_used >= tier.daily) {
    return { ok: false, reason: 'quota_daily', quota_info: quotaInfo(tier, entry) };
  }
  // 月闸 (无限版 Infinity 不会触发)
  const monthly = effectiveMonthly(tier, entry);
  if (monthly !== Infinity && entry.month_used >= monthly) {
    return { ok: false, reason: 'quota_monthly', quota_info: quotaInfo(tier, entry) };
  }
  entry.month_used += 1;
  entry.day_used += 1;
  entry.updated_at = now.getTime();
  scheduleSave();
  return { ok: true, reason: null, quota_info: quotaInfo(tier, entry) };
}

// 退还一条 (上游 5xx/超时等"我方原因没给出回复"时调用)。
//   旧码是"先扣费后调上游", 且没有任何退还路径 → 客户每次遇到服务端抖动都被白扣一条,
//   撞墙时提示还会说"额度已用完", 客户无法理解。
function refund(userId) {
  const uid = String(userId);
  const entry = state.get(uid);
  if (!entry) return false;
  if (Number.isFinite(entry.month_used) && entry.month_used > 0) entry.month_used -= 1;
  if (Number.isFinite(entry.day_used) && entry.day_used > 0) entry.day_used -= 1;
  entry.updated_at = Date.now();
  scheduleSave();
  return true;
}

// 加油包/推荐奖励入账: 抬高该用户当月月池上限。
//   ⚠ 旧版根本没有这个函数, 而 /internal/quota-bonus 路由却在调它 (TypeError → 500),
//     于是"客户花钱买的加油包"在云端**从未生效** —— 客户端本地看到 +700,
//     真正做硬闸的云端却仍在 2800 处砍断 → 客户付了钱还是被限流。
function addBonus(userId, amount) {
  const n = Math.floor(Number(amount));
  if (userId === undefined || userId === null || !Number.isFinite(n) || n <= 0) return 0;
  const uid = String(userId);
  const now = new Date();
  let entry = state.get(uid);
  if (!entry) {
    entry = buildEntry('none', false, now);
    state.set(uid, entry);
  } else {
    rollover(entry, entry.plan || 'none', entry.active !== false, now);
  }
  entry.bonus = (entry.bonus || 0) + n;
  entry.updated_at = Date.now();
  scheduleSave();
  console.log(`[QUOTA] addBonus uid=${uid} +${n} → bonus=${entry.bonus}`);
  return entry.bonus;
}

// 检查 (不消耗) — 用于前端 GET /quota 状态展示
function peek(userId, plan, active) {
  const effectivePlan = (active === false) ? 'none' : normalize(plan);
  const tier = TIER_QUOTAS[effectivePlan] || TIER_QUOTAS.none;
  const entry = state.get(String(userId));
  const now = new Date();
  if (!entry) {
    return {
      tier: tier.tier_name,
      monthly: tier.monthly === Infinity ? null : tier.monthly,
      month_used: 0,
      daily: tier.daily,
      day_used: 0,
      bonus: 0,
    };
  }
  // 只读: 不改内存状态 (旧码在 peek 里就地改账期, 读接口带了副作用)
  const mk = monthKey(now);
  const dk = dayKey(now);
  const month_used = entry.month_key === mk ? entry.month_used : 0;
  const day_used = entry.day_key === dk ? entry.day_used : 0;
  const bonus = entry.month_key === mk ? (entry.bonus || 0) : 0;
  const monthly = tier.monthly === Infinity ? Infinity : tier.monthly + bonus;
  return {
    tier: tier.tier_name,
    monthly: monthly === Infinity ? null : monthly,
    month_used,
    daily: tier.daily,
    day_used,
    bonus,
  };
}

load();
// 每 30s 强制刷盘 (防止防抖定时器一直没轮到)
const _flushTimer = setInterval(() => {
  pruneStale();
  persistNow();
}, 30000);
if (_flushTimer.unref) _flushTimer.unref();

// 退出前把最后一次计数落盘 (旧码没有这个钩子 → systemd restart 会丢掉最后 2s 的计数)
function flushAndExit(sig) {
  console.log(`[QUOTA] 收到 ${sig}, 落盘后退出`);
  try { persistNow(); } catch (_) {}
  process.exit(0);
}
process.on('SIGTERM', () => flushAndExit('SIGTERM'));
process.on('SIGINT', () => flushAndExit('SIGINT'));

module.exports = {
  consume,
  peek,
  normalize,
  refund,
  addBonus,
  isDegraded,
  degradedReason,
  TIER_QUOTAS,
  monthKey,
  dayKey,
};
