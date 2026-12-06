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

// ============================================================================
// v3 (老板 2026-11-25 定版 28/88/168 + 免费层 + 取消周额度):
//   · 新增 free 档: 永久免费, 20 条/天, 0 点(北京)重置, 不限月总量。
//     取代旧 trial「1 天/100 条」试用模式 —— auth 侧注册改发 plan='free' 永久证。
//   · std/pro 额度数字不变 (2,800 / 12,000)。周额度体系取消: 云端闸门从来只有
//     月池+日闸 (本文件从未有周闸), 周桶只存在于客户端 limits.rs 的本地显示,
//     付费即整月到账的语义由「锚点账期月池」(v5.8.17) 天然满足。
//   · unl 从「Infinity + 日 6,000」改为「明池 30,000/月 + 日 10,000 防刷」:
//     日闸撞顶可在软件内一键自助解封 (unsealDaily), 只解当日日闸,
//     月池 30,000 与加油包照旧口径继续管 —— 解封不穿经济模型。
//   · 加油包家族 (payment 侧 SKU, 11-29 起): std 14.9/500 / pro 39.9/1,500 / unl 99/5,000,
//     全部永久有效用到完为止 (bonus_left 机制不变); 旧包 9.9/700、28/3,000、48/7,500 停售,
//     payment 侧保留定义只为存量订单补账。
// ============================================================================
const TIER_QUOTAS = {
  free:    { monthly: Infinity, daily: 20,    tier_name: '免费版' },
  trial:   { monthly: 100,    daily: 100,  tier_name: '体验版' },   // 存量兼容: 在订 13 张 trial 证照旧用到期
  std:     { monthly: 2000,   daily: null, tier_name: '标准版' },   // 11-29 老板令: 对齐官网 48/138/328
  pro:     { monthly: 6000,   daily: null, tier_name: '专业版' },
  unl:     { monthly: 20000,  daily: 10000, tier_name: '畅享版' }, // 2 万/月 + 日 1 万防刷(可自助解封)
  // 兜底 (无 license / 认不出的档位字符串 / 鉴权服务查不通时的降级放行) → 落免费层。
  //   v3 起「确定的到期/未激活」不再走这里 (auth 侧到期=降级 free 证, 回复不能停=老板
// 100%必回铁律); 这个兜底只剩: ①鉴权抖动降级放行 ②陌生档位串。两处都按免费层给:
//   绝不白拿付费额度, 也绝不让一个到期客户突然全哑。
  none:    { monthly: Infinity, daily: 20,    tier_name: '免费版' },
};

// ============================================================================
// 2026-11-28 企微版上市: 双产品线额度表 (档位词表一致, 数字各线自配, 绝不互用)。
//   · weike = 上表原样 (存量个人微信 100% 零回退, quota_state.json 存量键零迁移);
//   · wecom = 叮当 v3 68/198/498 对应额度: free 20/日 (0点北京重置), std 4,000/月,
//     pro 20,000/月 (主推), unl 100,000/月 + 日 10,000 防刷可自助解封。
//     trial 仅作档位词兜底 (wecom 不发 trial 证)。
//   隔离的另一半在账本键: ledgerKey() — wecom 用 `wecom:<uid>` 独立账本,
//   weike 保持裸 `String(uid)` (存量文件零迁移, 两线条数互不串)。
// ============================================================================
const TIER_QUOTAS_WECOM = {
  free:    { monthly: Infinity, daily: 20,     tier_name: '免费版' },
  trial:   { monthly: 100,     daily: 100,   tier_name: '体验版' },
  std:     { monthly: 4000,    daily: null,  tier_name: '标准版' },
  pro:     { monthly: 20000,   daily: null,  tier_name: '专业版' },
  unl:     { monthly: 100000,  daily: 10000, tier_name: '畅享版' },
  none:    { monthly: Infinity, daily: 20,     tier_name: '免费版' },
};
// ============================================================================
// 2026-12-06 千牛版上市 (老板定价终令): 第三线额度表。
//   标准版 ¥239 = 6,000 条/月; 畅享版 ¥599 = 20,000 条/月;
//   日闸 5,000 防脚本刷量 (对齐千牛客户端 limits.rs UNL_DAILY, 客户端本地先拦,
//   云端是权威账本)。档位词表与客户端 Tier::{Trial,Std,Unl} 对齐: qn_* 证只发
//   std/unl 两档 (trial 证不进千牛线, 兜底保留仅为容错)。
//   账本键: `qn:<uid>` 全新账本, weike 裸 uid / wecom `wecom:<uid>` 均零迁移。
// ============================================================================
const TIER_QUOTAS_QIANNIU = {
  free:    { monthly: Infinity, daily: 20,    tier_name: '免费版' },
  trial:   { monthly: 100,     daily: 100,  tier_name: '体验版' },
  std:     { monthly: 6000,    daily: null,  tier_name: '标准版' },
  unl:     { monthly: 20000,   daily: 5000,  tier_name: '畅享版' },
  none:    { monthly: Infinity, daily: 20,    tier_name: '免费版' },
};
const TIER_QUOTAS_BY_LINE = { weike: TIER_QUOTAS, wecom: TIER_QUOTAS_WECOM, qianniu: TIER_QUOTAS_QIANNIU };
// 未知线一律落 weike —— 拼错的线绝不能拿到另一条线的额度表
const tierTableOf = (line) => TIER_QUOTAS_BY_LINE[line === 'wecom' || line === 'qianniu' ? line : 'weike'] || TIER_QUOTAS_BY_LINE.weike;
// 账本键: wecom/qianniu 独立前缀 (全新账本), weike 保持裸 uid (存量 quota_state.json 零迁移)
const ledgerKey = (userId, productLine) =>
  (productLine === 'wecom' ? `wecom:${String(userId)}`
    : productLine === 'qianniu' ? `qn:${String(userId)}`
    : String(userId));

// v3: unl 日闸自助解封的档位白名单 (只有畅享版有这条通道; free 的 20 条/天
//   是免费层的地板, 不解封 — 要更多走付费)。
const DAILY_UNSEAL_TIERS = new Set(['unl']);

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

// ============================================================================
// v5.8.17 (老板 9/14 令 "月额度不该按每月1号更新, 应按用户购买时间按月更新"):
//   月池账期锚点 = **当前有效 License 的 ActivatedAt** (购买/激活时刻), 之后每满一个月
//   在同一天同一时刻刷新; 例: 8/26 12:40 激活 → 每个月的 26 号 12:40 刷新。
//   为什么锚 ActivatedAt 而不是"续费日": 支付服务里 renew 是**同一条 License 顺延**
//   (ActivatedAt 不动), 而 new/upgrade/buyup 是**撤销旧证+插新证**并把 ActivatedAt 写成
//   当下 —— 也就是"续费不换刷新日, 升级当场重新起一个账期", 正好符合客户直觉。
//
//   自然月 1 号刷新的问题: 客户 9/28 买年卡, 用 3 天就被刷一次(白赚), 而 9/2 买的客户
//   要等到 10/1 才刷新, 跟自己付的钱对不上号; 客户心里那一个月是"买到下个月同一天"。
//
//   日池不动 (仍按北京时间自然日) —— 天是自然天, 没有"购买日"概念。
//   无锚点 (老数据/verify 降级) → 退回自然月, 保证永远有一个确定账期, 不会漏算。
// ============================================================================

/** 时间戳 → 北京时间的墙钟分量 (用于按"北京几点"对齐) */
function bjParts(ms) {
  const t = new Date(ms + TZ_OFFSET_MS);
  return {
    y: t.getUTCFullYear(),
    m: t.getUTCMonth(),
    day: t.getUTCDate(),
    hh: t.getUTCHours(),
    mi: t.getUTCMinutes(),
    ss: t.getUTCSeconds(),
    ms: t.getUTCMilliseconds(),
  };
}

/** 锚点之后第 k 个整月的刷新时刻 (UTC 毫秒); 短月夹取到该月最后一天(1/31 → 2/28 → 3/31) */
function anniversaryMs(anchorMs, k) {
  const a = bjParts(anchorMs);
  const total = a.m + k;
  const y = a.y + Math.floor(total / 12);
  const m = ((total % 12) + 12) % 12;
  const lastDay = new Date(Date.UTC(y, m + 1, 0)).getUTCDate(); // 该月天数
  const day = Math.min(a.day, lastDay);
  return Date.UTC(y, m, day, a.hh, a.mi, a.ss, a.ms) - TZ_OFFSET_MS;
}

/** now 落在第几个账期 (从 0 开始); 各周年严格递增, 故用月差估算后可立即校正 */
function cycleIndexOf(anchorMs, nowMs) {
  const a = bjParts(anchorMs);
  const n = bjParts(nowMs);
  let k = (n.y - a.y) * 12 + (n.m - a.m);
  if (k < 0) k = 0;
  while (k > 0 && anniversaryMs(anchorMs, k) > nowMs) k--;
  while (anniversaryMs(anchorMs, k + 1) <= nowMs) k++;
  return k;
}

/** 当前账期的键 (锚点账期用起点的北京日期 YYYY-MM-DD; 无锚点返回 null 走自然月) */
function cycleKey(anchorMs, nowMs) {
  if (!Number.isFinite(anchorMs)) return null;
  const t = bj(new Date(anniversaryMs(anchorMs, cycleIndexOf(anchorMs, nowMs))));
  return `${t.getUTCFullYear()}-${String(t.getUTCMonth() + 1).padStart(2, '0')}-${String(t.getUTCDate()).padStart(2, '0')}`;
}

/** 下一次月池刷新时刻 (unix 秒) —— 供客户端显示, 有锚点按购买日, 无锚点按自然月 */
function nextMonthResetTs(anchorMs, nowMs) {
  if (Number.isFinite(anchorMs)) {
    return Math.floor(anniversaryMs(anchorMs, cycleIndexOf(anchorMs, nowMs) + 1) / 1000);
  }
  const t = bj(new Date(nowMs));
  const y = t.getUTCFullYear();
  const m = t.getUTCMonth();
  return Math.floor((Date.UTC(y, m + 1, 1, 0, 0, 0) - TZ_OFFSET_MS) / 1000);
}

/**
 * v5.8.17 迁移判定: 这条记录的月池计数是否应当**延续**到新账期 (而不是清零)。
 *   场景: 上线那一刻, 所有客户存的还是旧口径的自然月键 "YYYY-MM"; 直接按新键比对会被当成
 *   跨账期 → 全部清零 = 白送一个月额度。所以当"旧键恰好是当前自然月"时保留计数, 只换键。
 *   只认当前自然月: 更早的旧键说明这条记录早已过期未用, 不该把陈年计数带过来。
 *   ⚠ 闸门(consume/rollover) 与显示(peek) 必须走同一个判定 —— 否则会出现"面板显示 0,
 *     一发消息却被月池拦下"这种没法解释的现象。
 */
function keepCountOnSwitch(entryMonthKey, now) {
  return (
    typeof entryMonthKey === 'string' &&
    entryMonthKey.length === 7 && // 旧口径 "YYYY-MM"; 新口径是 10 字符
    entryMonthKey === monthKey(now)
  );
}

// v5.8.18 (老板 9/14 令 "加油包改为用完为止"):
//   旧口径 bonus 是"本月上限的加成", 跟着账期翻页一起清零 —— 客户花钱买的条数若当月没用完
//   就**凭空作废**, 属于侵占已付费资产。新口径 bonus_left = **剩余加油包条数**, 跨账期不清零,
//   用到 0 为止; 只有"真的用掉"才会减少。
//   扣费顺序: 先用套餐月池(每月会重置, 先用对客户更有利), 月池用满后再动 bonus_left。
//
//   旧数据迁移: 旧字段 bonus 记的是"加成总量", 其中已被消耗掉的部分 =
//   max(0, month_used - 套餐月池上限) (旧闸门允许 month_used 涨到 月池+bonus)。
//   故 bonus_left = max(0, 旧bonus - 已从bonus消耗的)。用当前记录里已有的 plan/month_used
//   即可算出, 不需要额外状态。宁可多留也不少给 (客户的付费资产不静默没收)。
function migrateBonusLeft(entry, monthUsed, plan) {
  const already = Number(entry.bonus_left);
  if (Number.isFinite(already) && already >= 0) return already;
  const legacy = Number.isFinite(Number(entry.bonus)) && Number(entry.bonus) >= 0 ? Number(entry.bonus) : 0;
  if (legacy === 0) return 0;
  const cap = (TIER_QUOTAS[normalize(plan)] || TIER_QUOTAS.none).monthly;
  const consumedFromBonus = cap === Infinity ? 0 : Math.max(0, monthUsed - cap);
  return Math.max(0, legacy - consumedFromBonus);
}

// uid(String) -> { plan, active, month_used, month_key, day_used, day_key, bonus_left,
//                  unsealed_day, updated_at }
//   unsealed_day (v3): 已自助解封的日账期键; 只在 tier 属 DAILY_UNSEAL_TIERS 时参与日闸豁免。
const state = new Map();

// 状态文件不可用时置位, /health 会暴露 (运维可见, 不静默)
let DEGRADED = false;
function isDegraded() {
  return DEGRADED;
}
function degradedReason() {
  return DEGRADED ? 'quota_state_unreadable' : null;
}

/** 运维/自测: 当前内存账本条目数 (不含任何用量明细, 可公开)。用于断言"清理确实回收了内存"。 */
function entryCount() {
  return state.size;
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
    const plan = typeof entry.plan === 'string' ? entry.plan : 'none';
    const monthUsed = Number.isFinite(mu) && mu >= 0 ? mu : 0;
    // 统一用 String(uid) 作为键。
    //   旧实现写入用原值(可能是 number)、load 用 parseInt → 类型不一致时重启后全部 get 不到, 等于清零。
    state.set(String(uid), {
      plan,
      active: entry.active !== false,
      month_used: monthUsed,
      month_key: typeof entry.month_key === 'string' ? entry.month_key : monthKey(),
      day_used: Number.isFinite(du) && du >= 0 ? du : 0,
      day_key: typeof entry.day_key === 'string' ? entry.day_key : dayKey(),
      bonus_left: migrateBonusLeft(entry, monthUsed, plan),
      unsealed_day: typeof entry.unsealed_day === 'string' ? entry.unsealed_day : null, // v3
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
//   ⚠ v5.8.18: **持有未用完加油包的记录一律不删** —— 加油包现在跨账期有效、用到完为止,
//   删掉等于把客户已付费的条数直接没收。这类记录数量极少, 留着的内存代价可忽略。
//   ⚠ v3 追加: **持有自助解封标记的行同样不删** (数据量小, 留着无成本; 删了会让次日
//   日闸重新生效的审计语义丢一半)。
function pruneStale() {
  const cutoffKey = monthKey(new Date(Date.now() - 92 * 86400000));
  let removed = 0;
  let keptForBonus = 0;
  for (const [uid, entry] of state.entries()) {
    if (typeof entry.month_key === 'string' && entry.month_key < cutoffKey) {
      if ((Number(entry.bonus_left) || 0) > 0) {
        keptForBonus++;
        continue;
      }
      state.delete(uid);
      removed++;
    }
  }
  if (removed > 0) console.log(`[QUOTA] prune ${removed} 条过期账期记录 (cutoff<${cutoffKey})`);
  if (keptForBonus > 0) console.log(`[QUOTA] prune 保留 ${keptForBonus} 条记录 (仍有未用完的加油包, 不能没收)`);
}

function normalize(plan) {
  if (!plan) return 'none';
  const p = String(plan).toLowerCase();
  if (p.includes('unl')) return 'unl';
  if (p.includes('pro')) return 'pro';
  if (p.includes('trial')) return 'trial';
  if (p === 'free' || p.includes('free')) return 'free'; // v3: 免费层 (auth 注册发的永久证)
  if (p.includes('std') || p.includes('monthly') || p.includes('quarterly') || p.includes('yearly')) return 'std';
  // 认不出的档位一律按免费层计 (v3: 旧口径按未激活 500/150, 现免费层 30/天更安全侧)
  console.warn(`[QUOTA] 未知档位 plan="${plan}" → 按免费层(20/日)处理`);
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
    bonus_left: 0,
    unsealed_day: null, // v3
    updated_at: 0,
  };
}

// 对齐到当前账期 (跨账期/跨日归零) + 脏字段自愈
//   anchorMs (v5.8.17): 购买/激活时刻; 有锚点按"每月同一天同一时刻"切账期, 无锚点按自然月
//   v5.8.18: **bonus_left 绝不随账期清零** (老板 9/14 "加油包改为用完为止") —— 付费买来的
//   条数只有真的用掉才减少, 翻账期不动它。
//   v3: 日闸自助解封只在 day_key 变化时自然失效 (unsealed_day != 当日 key = 未解封)。
function rollover(entry, effPlan, active, now, anchorMs) {
  const ck = cycleKey(anchorMs, now.getTime());
  const mk = ck || monthKey(now);
  const dk = dayKey(now);
  if (entry.month_key !== mk) {
    // v5.8.17 迁移: 从"自然月键(YYYY-MM)"首次切到"购买日账期键(YYYY-MM-DD)"时**只换键、不清零**
    //   —— 否则上线当场所有客户白拿一个月额度。判定与 peek 共用 keepCountOnSwitch (口径一致)。
    if (keepCountOnSwitch(entry.month_key, now)) {
      // 日志不带 uid (用量文件里已有 uid, 日志按最小暴露原则只报账期切换)
      console.log(`[QUOTA] 账期迁移(自然月→购买日): ${entry.month_key} → ${mk}, 保留 month_used=${entry.month_used} bonus_left=${entry.bonus_left || 0}`);
    } else {
      entry.month_used = 0;
      // 注意: 这里**不清 bonus_left** (v5.8.18 用完为止)
    }
    entry.month_key = mk;
  }
  if (entry.day_key !== dk) {
    entry.day_key = dk;
    entry.day_used = 0;
  }
  if (!Number.isFinite(entry.month_used) || entry.month_used < 0) entry.month_used = 0;
  if (!Number.isFinite(entry.day_used) || entry.day_used < 0) entry.day_used = 0;
  if (!Number.isFinite(entry.bonus_left) || entry.bonus_left < 0) {
    entry.bonus_left = migrateBonusLeft(entry, entry.month_used || 0, effPlan);
  }
  if (typeof entry.unsealed_day !== 'string') entry.unsealed_day = null;
  entry.plan = effPlan;
  entry.active = active !== false;
}

function effectiveMonthly(tier, entry) {
  // 展示用总量 = 套餐月池 + 剩余加油包; 加油包只影响月池显示, 不动日池
  return tier.monthly === Infinity ? Infinity : tier.monthly + (entry.bonus_left || 0);
}

//   tierKey (v3): 归一后的档位串 (normalize(plan)), quotaInfo 靠它判「日闸可否自助解封」——
//     tier_name 是中文展示名, 不能拿来当键用 (旧稿在这混过, 字段会恒 false)。
function quotaInfo(tier, entry, tierKey) {
  const monthly = effectiveMonthly(tier, entry);
  return {
    tier: tier.tier_name,
    monthly: monthly === Infinity ? null : monthly, // null = 不限 (JSON 表达不了 Infinity)
    month_used: entry.month_used,
    // v5.8.18: bonus_left = 剩余加油包条数 (跨账期不清零, 用到 0 为止)。
    //   同时给出 bonus 别名, 兼容仍在读旧字段的客户端展示。
    bonus_left: entry.bonus_left || 0,
    bonus: entry.bonus_left || 0,
    daily: tier.daily,
    day_used: entry.day_used,
    // v3: 日闸自助解封状态, 供客户端决定"撞日墙时弹不弹解封卡"。
    daily_unsealed: entry.unsealed_day === entry.day_key && DAILY_UNSEAL_TIERS.has(tierKey),
  };
}

// 检查 + 占用一条 quota; 返回 {ok, reason, quota_info}
//   reason=null=放行; 'quota_monthly'/'quota_daily'=撞墙
//   anchorMs (v5.8.17): 购买/激活时刻 (来自 License.ActivatedAt), 决定月池账期边界
function consume(userId, plan, active, anchorMs, productLine = 'weike') {
  const line = productLine === 'wecom' || productLine === 'qianniu' ? productLine : 'weike';
  const tierTable = tierTableOf(line);
  const uid = ledgerKey(userId, line); // wecom: `wecom:<uid>` 独立账本; weike: 存量裸 uid
  const effectivePlan = (active === false) ? 'none' : normalize(plan);
  const tier = tierTable[effectivePlan] || tierTable.none;
  const now = new Date();
  let entry = state.get(uid);
  if (!entry) {
    entry = buildEntry(effectivePlan, active, now);
    // 新建条目直接用锚点账期键 (否则第一次消费会被当成"跨账期"白清一次)
    const ck = cycleKey(anchorMs, now.getTime());
    if (ck) entry.month_key = ck;
    state.set(uid, entry);
  } else {
    rollover(entry, effectivePlan, active, now, anchorMs);
  }
  // 日闸 (v3: 命中 DAILY_UNSEAL_TIERS 且当日已自助解封 → 跳过日闸; 月池与包照管)
  const unsealedToday =
    entry.unsealed_day === dayKey(now) && DAILY_UNSEAL_TIERS.has(effectivePlan);
  if (tier.daily != null && !unsealedToday && entry.day_used >= tier.daily) {
    return { ok: false, reason: 'quota_daily', quota_info: quotaInfo(tier, entry, effectivePlan) };
  }
  // 月闸 (v5.8.18): 两个桶 —— 套餐月池 (每账期重置) 与 剩余加油包 (用到完为止)。
  //   任一还有余量即放行; 都空了才拦。免费/旧不限量 (Infinity) 不触发。
  const cap = tier.monthly;
  const monthlyLeft = cap === Infinity ? Infinity : Math.max(0, cap - entry.month_used);
  const bonusLeft = entry.bonus_left || 0;
  if (monthlyLeft <= 0 && bonusLeft <= 0) {
    return { ok: false, reason: 'quota_monthly', quota_info: quotaInfo(tier, entry, effectivePlan) };
  }
  // 扣费: 先动套餐月池 (每月会重置, 先用对客户更有利), 用满后再动加油包
  if (monthlyLeft > 0) {
    entry.month_used += 1;
  } else {
    entry.bonus_left = bonusLeft - 1;
  }
  entry.day_used += 1;
  entry.updated_at = now.getTime();
  scheduleSave();
  return { ok: true, reason: null, quota_info: quotaInfo(tier, entry, effectivePlan) };
}

// 退还一条 (上游 5xx/超时等"我方原因没给出回复"时调用)。
//   旧码是"先扣费后调上游", 且没有任何退还路径 → 客户每次遇到服务端抖动都被白扣一条,
//   撞墙时提示还会说"额度已用完", 客户无法理解。
//
//   v5.8.18 (加油包可跨账期后必须重做退款方向): 两个桶时"最后一条扣在哪"在
//   month_used == 套餐上限 这一点上无法精确还原 (没有逐条流水)。取舍原则 = **绝不误增
//   永久性资产**: month_used > 0 就退回月池 (月池本来每账期重置, 退多一条零成本),
//   只有 month_used 已是 0 时才回补加油包。宁可客户少拿一条永久额度, 也不能凭白多给。
function refund(userId, productLine = 'weike') {
  const uid = ledgerKey(userId, productLine === 'wecom' || productLine === 'qianniu' ? productLine : 'weike');
  const entry = state.get(uid);
  if (!entry) return false;
  const hadMonth = Number.isFinite(entry.month_used) && entry.month_used > 0;
  if (hadMonth) {
    entry.month_used -= 1;
  } else {
    entry.bonus_left = (Number(entry.bonus_left) || 0) + 1;
  }
  if (Number.isFinite(entry.day_used) && entry.day_used > 0) entry.day_used -= 1;
  entry.updated_at = Date.now();
  scheduleSave();
  return true;
}

// 加油包/推荐奖励入账: 增加该用户的**剩余加油包条数** (v5.8.18: 跨账期累计, 用到完为止)。
//   ⚠ 旧版根本没有这个函数, 而 /internal/quota-bonus 路由却在调它 (TypeError → 500),
//     于是"客户花钱买的加油包"在云端**从未生效** —— 客户端本地看到 +700,
//     真正做硬闸的云端却仍在 2800 处砍断 → 客户付了钱还是被限流。
function addBonus(userId, amount, productLine = 'weike') {
  const n = Math.floor(Number(amount));
  if (userId === undefined || userId === null || !Number.isFinite(n) || n <= 0) return 0;
  const line = productLine === 'wecom' || productLine === 'qianniu' ? productLine : 'weike';
  const uid = ledgerKey(userId, line); // 条数入对应产品线账本 (绝不互用)
  const now = new Date();
  let entry = state.get(uid);
  if (!entry) {
    entry = buildEntry('none', false, now);
    state.set(uid, entry);
  } else {
    rollover(entry, entry.plan || 'none', entry.active !== false, now);
  }
  // 多次购买 = 累加剩余 (绝不覆盖, 否则第二单会抹掉第一单没用的余额)
  entry.bonus_left = (Number(entry.bonus_left) || 0) + n;
  entry.updated_at = Date.now();
  scheduleSave();
  console.log(`[QUOTA] addBonus uid=${uid} line=${line} +${n} → bonus_left=${entry.bonus_left}`);
  return entry.bonus_left;
}

// 批量扣减 (2026-10-01 老板令「解析一个知识文件扣除5条信息额度」): 知识文档解析等
//   "非对话型消耗"走这里; 对话链路仍走 consume (逐条、含日闸)。
//   口径与 consume 一致: 先扣套餐月池、用满后再扣加油包 (对客户有利方向); 日池同样累加
//   (解析也是用户的实际消耗, 不占日池会与"日上限"口径打架)。
//   余量不足 = 整笔拒绝 (ok:false), 绝不部分扣 —— 否则解析失败客户既没拿到知识又被扣残条数。
//   返回 {ok, reason, deducted, quota_info}: deducted=实际扣除条数 (无限版仍记 month_used)。
function deduct(userId, plan, active, anchorMs, amount, productLine = 'weike') {
  const n = Math.floor(Number(amount));
  if (userId === undefined || userId === null || !Number.isFinite(n) || n <= 0) {
    return { ok: false, reason: 'bad_amount', deducted: 0 };
  }
  const line = productLine === 'wecom' || productLine === 'qianniu' ? productLine : 'weike';
  const tierTable = tierTableOf(line);
  const uid = ledgerKey(userId, line);
  const effectivePlan = (active === false) ? 'none' : normalize(plan);
  const tier = tierTable[effectivePlan] || tierTable.none;
  const now = new Date();
  let entry = state.get(uid);
  if (!entry) {
    entry = buildEntry(effectivePlan, active, now);
    const ck = cycleKey(anchorMs, now.getTime());
    if (ck) entry.month_key = ck;
    state.set(uid, entry);
  } else {
    rollover(entry, effectivePlan, active, now, anchorMs);
  }
  const cap = tier.monthly;
  const monthlyLeft = cap === Infinity ? Infinity : Math.max(0, cap - entry.month_used);
  const bonusLeft = entry.bonus_left || 0;
  // 余量判定: 无限版永放行; 否则月池+加油包之和必须 >= n
  if (cap !== Infinity && monthlyLeft + bonusLeft < n) {
    return { ok: false, reason: 'quota_monthly', deducted: 0, quota_info: quotaInfo(tier, entry, effectivePlan) };
  }
  // 先月池后加油包 (与 consume 同向); 无限版只记 used, 不必碰桶
  let rest = n;
  const fromMonth = monthlyLeft === Infinity ? n : Math.min(monthlyLeft, rest);
  entry.month_used += fromMonth;
  rest -= fromMonth;
  if (rest > 0) entry.bonus_left = bonusLeft - rest;
  entry.day_used += n;
  entry.updated_at = Date.now();
  scheduleSave();
  console.log(`[QUOTA] deduct uid=${uid} -${n} (月池-${fromMonth}${rest > 0 ? ` 加油包-${rest}` : ''}) → month_used=${entry.month_used} bonus_left=${entry.bonus_left || 0}`);
  return { ok: true, reason: null, deducted: n, quota_info: quotaInfo(tier, entry, effectivePlan) };
}

// 检查 (不消耗) — 用于前端 GET /quota 状态展示
//   anchorMs (v5.8.17): 购买/激活时刻。返回 month_reset_ts(下一次刷新, unix 秒) 与
//   month_anchor(是否按购买日锚定), 客户端据此显示"本月额度刷新" —— 权威值来自服务端,
//   客户端不再自己按自然月推算 (两边口径不一致会出现"显示 10/1 实际 9/26 刷新")。
function peek(userId, plan, active, anchorMs, productLine = 'weike') {
  const line = productLine === 'wecom' || productLine === 'qianniu' ? productLine : 'weike';
  const tierTable = tierTableOf(line);
  const effectivePlan = (active === false) ? 'none' : normalize(plan);
  const tier = tierTable[effectivePlan] || tierTable.none;
  const entry = state.get(ledgerKey(userId, line));
  const now = new Date();
  const anchored = Number.isFinite(anchorMs);
  const month_reset_ts = nextMonthResetTs(anchorMs, now.getTime());
  const base = {
    month_reset_ts,
    month_anchored: anchored,
  };
  if (!entry) {
    return {
      ...base,
      tier: tier.tier_name,
      monthly: tier.monthly === Infinity ? null : tier.monthly,
      month_used: 0,
      daily: tier.daily,
      day_used: 0,
      bonus_left: 0,
      bonus: 0,
      daily_unsealed: false, // v3
    };
  }
  // 只读: 不改内存状态 (旧码在 peek 里就地改账期, 读接口带了副作用)
  const ck = cycleKey(anchorMs, now.getTime());
  const mk = ck || monthKey(now);
  const dk = dayKey(now);
  // 与 rollover 同一口径: 迁移期(旧自然月键==当前自然月)保留计数, 否则跨账期清零
  const sameCycle = entry.month_key === mk || keepCountOnSwitch(entry.month_key, now);
  const month_used = sameCycle ? entry.month_used : 0;
  const day_used = entry.day_key === dk ? entry.day_used : 0;
  // v5.8.18: 加油包不随账期清零 → 显示值与闸门口径一致 (超期也照样算数)
  const bonusLeft = Math.max(0, Number(entry.bonus_left) || 0);
  const monthly = tier.monthly === Infinity ? Infinity : tier.monthly + bonusLeft;
  return {
    ...base,
    tier: tier.tier_name,
    monthly: monthly === Infinity ? null : monthly,
    month_used,
    daily: tier.daily,
    day_used,
    bonus_left: bonusLeft,
    bonus: bonusLeft,
    daily_unsealed: entry.unsealed_day === dk && DAILY_UNSEAL_TIERS.has(effectivePlan), // v3
  };
}

// ============================================================================
// v3 (老板 2026-11-25 定版): 畅享版日闸自助解封 (对齐叮当 v3 unseal_today 口径)。
//   · 只解**当日日闸** (10,000/天); 月池 30,000 与加油包不受影响 → 解封不穿经济模型。
//   · 只对 DAILY_UNSEAL_TIERS (unl) 开放; free 的 20 条/天是地板, 不可解。
//   · unsealed_day 存当日 day_key; 次日自然失效。审计: quota_state 行内字段 +
//     /var/log/wechatbot-ai.log 一行 (不记聊天内容, 只记 uid/动作)。
//   · 服务端鉴权 (谁能调这个接口) 在 server.js 侧: 环回 + INTERNAL_TOKEN (与现网一致)。
//   返回 {ok, reason?, daily_left_hint}
// ============================================================================
function unsealDaily(userId, plan, productLine = 'weike') {
  const line = productLine === 'wecom' || productLine === 'qianniu' ? productLine : 'weike';
  const uid = ledgerKey(userId, line);
  const effectivePlan = normalize(plan);
  if (!DAILY_UNSEAL_TIERS.has(effectivePlan)) {
    return { ok: false, reason: 'tier_not_allowed' };
  }
  const now = new Date();
  let entry = state.get(uid);
  if (!entry) {
    entry = buildEntry(effectivePlan, true, now);
    state.set(uid, entry);
  } else {
    rollover(entry, effectivePlan, entry.active !== false, now);
  }
  const dk = dayKey(now);
  if (entry.unsealed_day === dk) {
    return { ok: true, reason: 'already', daily_left_hint: Infinity };
  }
  entry.unsealed_day = dk;
  entry.updated_at = now.getTime();
  scheduleSave();
  console.log(`[QUOTA] unsealDaily uid=${uid} line=${line} day=${dk} (畅享版当日日闸自助解封, 月池照管)`);
  return { ok: true, daily_left_hint: Infinity };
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
  deduct,
  unsealDaily, // v3
  isDegraded,
  degradedReason,
  TIER_QUOTAS,
  // 2026-11-28 双产品线: 独立账本键与按线额度表 (weike 存量零迁移, wecom 全新账本)
  ledgerKey,
  TIER_QUOTAS_BY_LINE,
  tierTableOf,
  monthKey,
  dayKey,
  // v5.8.17: 导出账期函数供自测 (scripts/quota-cycle-selftest.cjs) 与运维核对
  cycleKey,
  nextMonthResetTs,
  anniversaryMs,
  cycleIndexOf,
  keepCountOnSwitch,
  // v5.8.18: 加油包迁移函数 (旧 bonus → 新 bonus_left) 导出供自测与人工核对
  migrateBonusLeft,
  // v5.8.18: 老记录清理导出供自测 —— 关键回归是"持有未用完加油包的记录不得被删"
  pruneStale,
  entryCount,
};
