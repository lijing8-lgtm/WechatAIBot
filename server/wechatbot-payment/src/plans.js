// plans.js — 2026-11-28 企微版上市 · 双产品线定价与产品线助手 (纯数据/纯函数, 无 DB 无 HTTP)
// 单独成文件为了可单测 (server.js require 即连 MySQL + 监听端口, 测不了)。
//
// 铁律 (老板 2026-11-28 拍板):
//   · 微客AI助手 (weike, 个人微信) 与 微客企微AI助手 (wecom) 套餐**严格隔离、绝不互用**;
//   · 所有未带 X-Product-Line / product_line 的请求一律按 weike —— 存量 100% 零回退;
//   · wecom 定价 = 叮当小宝 v3 体系 68/198/498; 禁用「7 天试用」「无限版」字样;
//   · 免费层体验加油包 pack1000_std ¥19.9/1,000 条终身限购 1 次 (记账闸在 create-order,
//     见 server.js wecomFreePackGateBlocked); std 及以上不限次。
//
// ⚠ 渠道 (agent.js) 只对 weike 生效: PLANS 常量 = PLANS_BY_LINE.weike,
//   AGENT.assertPricesConsistent(PLANS) 口径不变, 渠道价目表零改动。

// 产品线解析: header 优先, body/query 兜底 (Express 路由内 req.body 已解析)。
// 未知值一律落 weike —— 拼错标头绝不能把客户落到另一条线的账上。
// 2026-12-06 千牛版上市 (老板定价终令): 第三线 qianniu (微客AI助手·千牛版, 独立仓独立身份)。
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

// Licenses.Plan (std_monthly / pro_yearly / free / trial / 裸 monthly...) → 档位键
// (与 ai quota.js normalize 同口径; 两条线共用 —— 档位词表一致, 额度数字各线自配)
const normalizeTierKey = (p) => {
  const s = String(p || '').toLowerCase();
  if (s.includes('unl')) return 'unl';
  if (s.includes('pro')) return 'pro';
  if (s === 'free' || s.includes('free')) return 'free';
  if (s.includes('trial')) return 'trial';
  if (s.includes('std') || s.includes('monthly') || s.includes('quarterly') || s.includes('yearly')) return 'std';
  return 'free'; // none/陌生 → 与免费层同级
};

const TIER_ORDER = ["free", "std", "pro", "unl"];
const tierRank = (t) => Math.max(0, TIER_ORDER.indexOf(t));

// ============================== weike (个人微信, 12-06 老板令: 68/178/488 · 年卡=月价×10 · 季卡停售 · 取消首月特惠 · 单一加油包 ¥19.9/500) ==============================
//   双端闸 (12-06 老板确认语义): 标准版 ¥68 = 仅个微; 专业版 ¥178 / 畅享版 ¥488 = 个微+企微双端
//   (前端 wecomLocked 与后端 monitor_start 硬闸均按 tier∈{专业版,畅享版} 放行, 档位名未动, 零代码改动)
//   年卡价 = 月价×10 (充10送2), 与官网 index.html 定价表逐字对齐; 季卡 hidden 停售 (存量 PENDING 单仍可补账)。
const PLANS_WEIKE = {
  std_monthly:   { id: "std_monthly",   tier: "标准版", price: 68,   days: 30,  quota: "2,000 条/月",  label: "标准版 · ¥68/月" },
  std_quarterly: { id: "std_quarterly", tier: "标准版", price: 118,  days: 90,  quota: "2,000 条/月",  label: "标准版 · ¥118/季 (停售)", hidden: true },
  std_yearly:    { id: "std_yearly",    tier: "标准版", price: 680,  days: 365, quota: "2,000 条/月",  label: "标准版 · ¥680/年 (充10送2)" },
  pro_monthly:   { id: "pro_monthly",   tier: "专业版", price: 178,  days: 30,  quota: "6,000 条/月",  label: "专业版 · ¥178/月" },
  pro_quarterly: { id: "pro_quarterly", tier: "专业版", price: 338,  days: 90,  quota: "6,000 条/月",  label: "专业版 · ¥338/季 (停售)", hidden: true },
  pro_yearly:    { id: "pro_yearly",    tier: "专业版", price: 1780, days: 365, quota: "6,000 条/月",  label: "专业版 · ¥1,780/年 (充10送2)" },
  unl_monthly:   { id: "unl_monthly",   tier: "畅享版", price: 488,  days: 30,  quota: "2万条/月 · 日万条可自助加急", label: "畅享版 · ¥488/月" },
  unl_quarterly: { id: "unl_quarterly", tier: "畅享版", price: 808,  days: 90,  quota: "2万条/月 · 日万条可自助加急", label: "畅享版 · ¥808/季 (停售)", hidden: true },
  unl_yearly:    { id: "unl_yearly",    tier: "畅享版", price: 4880, days: 365, quota: "2万条/月 · 日万条可自助加急", label: "畅享版 · ¥4,880/年 (充10送2)" },
  pack500_std:   { id: "pack500_std",   tier: "加油包", price: 19.9, days: 0,   quota: "+500 条 永久",   label: "加油包 · ¥19.9/500条 (永久有效, 可购1-99包)" },
  pack1500_pro:  { id: "pack1500_pro",  tier: "加油包", price: 39.9, days: 0,   quota: "+1,500 条 永久", label: "专业加油包 · ¥39.9/1,500条 (停售)", hidden: true },
  pack5000_unl:  { id: "pack5000_unl",  tier: "加油包", price: 99,   days: 0,   quota: "+5,000 条 永久", label: "畅享加油包 · ¥99/5,000条 (停售)", hidden: true },
  // 停售旧包 (老板 11-29): 购买页不再出现; 保留定义只为存量 PENDING 单仍能激活/补账
  pack700_std:   { id: "pack700_std",   tier: "加油包", price: 9.9,  days: 0,   quota: "+700 条 永久",   label: "标准加油包 · ¥9.9/700条 (停售)", hidden: true },
  pack3000_pro:  { id: "pack3000_pro",  tier: "加油包", price: 28,   days: 0,   quota: "+3,000 条 永久", label: "专业加油包 · ¥28/3,000条 (停售)", hidden: true },
  pack7500_unl:  { id: "pack7500_unl",  tier: "加油包", price: 48,   days: 0,   quota: "+7,500 条 永久", label: "畅享加油包 · ¥48/7,500条 (停售)", hidden: true },
  access_fee:    { id: "access_fee",    tier: "接入费", price: 99,   days: 0,  quota: "一次性",       label: "接入费 ¥99（一次性）" },
};

// ============================== wecom (企微, 2026-11-28 叮当 v3 定价) ==============================
const PLANS_WECOM = {
  std_monthly:     { id: "std_monthly",     tier: "标准版", price: 68,   days: 30,  quota: "4,000 条/月",    label: "标准版 · ¥68/月" },
  std_quarterly:   { id: "std_quarterly",   tier: "标准版", price: 168,  days: 90,  quota: "4,000 条/月",    label: "标准版 · ¥168/季 (省¥36)" },
  std_yearly:      { id: "std_yearly",      tier: "标准版", price: 680,  days: 365, quota: "4,000 条/月",    label: "标准版 · ¥680/年 (充10送2)" },
  pro_monthly:     { id: "pro_monthly",     tier: "专业版", price: 198,  days: 30,  quota: "20,000 条/月",   label: "专业版 · ¥198/月 (推荐)" },
  pro_quarterly:   { id: "pro_quarterly",   tier: "专业版", price: 498,  days: 90,  quota: "20,000 条/月",   label: "专业版 · ¥498/季 (省¥96)" },
  pro_yearly:      { id: "pro_yearly",      tier: "专业版", price: 1980, days: 365, quota: "20,000 条/月",   label: "专业版 · ¥1,980/年 (充10送2)" },
  unl_monthly:     { id: "unl_monthly",     tier: "畅享版", price: 498,  days: 30,  quota: "100,000 条/月 · 日闸可自助解封", label: "畅享版 · ¥498/月" },
  unl_quarterly:   { id: "unl_quarterly",   tier: "畅享版", price: 1248, days: 90,  quota: "100,000 条/月 · 日闸可自助解封", label: "畅享版 · ¥1,248/季 (省¥246)" },
  unl_yearly:      { id: "unl_yearly",      tier: "畅享版", price: 4980, days: 365, quota: "100,000 条/月 · 日闸可自助解封", label: "畅享版 · ¥4,980/年 (充10送2)" },
  pack1000_std:    { id: "pack1000_std",    tier: "加油包", price: 19.9, days: 0,   quota: "+1,000 条 永久",  label: "体验加油包 · ¥19.9/1,000条 (免费版限购1次)" },
  pack5000_pro:    { id: "pack5000_pro",    tier: "加油包", price: 68,   days: 0,   quota: "+5,000 条 永久",  label: "专业加油包 · ¥68/5,000条 (永久有效)" },
  pack25000_unl:   { id: "pack25000_unl",   tier: "加油包", price: 168,  days: 0,   quota: "+25,000 条 永久", label: "畅享加油包 · ¥168/25,000条 (永久有效)" },
};

// ============================== qianniu (微客AI助手·千牛版, 2026-12-06 老板定价终令) ==============================
//   只卖两档: 标准版 ¥239/月 (6,000条/月) / 畅享版 ¥599/月 (20,000条/月);
//   年付 = 月价×10 (充10送2): ¥2,390 / ¥5,990。两档都含个微+企微+千牛三端自动回复、额度共享。
//   加油包沿用单一 ¥19.9/500 (与 weike 线同 SKU 名 pack500_std, 各线账本隔离)。
//   季卡不发 (两档制, 老板令"千牛版只需要2个挡位"); 高级功能 (快递/语音/天气) 归畅享专属。
//   ⚠ qn_* 前缀是千牛线独占 id 空间: 客户端套餐表按 qn_* 取价, weike/wecom 的 std_*/unl_* 不受影响。
const PLANS_QIANNIU = {
  qn_std_monthly: { id: "qn_std_monthly", tier: "标准版", price: 239,  days: 30,  quota: "6,000 条/月",  label: "标准版 · ¥239/月" },
  qn_std_yearly:  { id: "qn_std_yearly",  tier: "标准版", price: 2390, days: 365, quota: "6,000 条/月",  label: "标准版 · ¥2,390/年 (充10送2)" },
  qn_unl_monthly: { id: "qn_unl_monthly", tier: "畅享版", price: 599,  days: 30,  quota: "2万条/月",     label: "畅享版 · ¥599/月" },
  qn_unl_yearly:  { id: "qn_unl_yearly",  tier: "畅享版", price: 5990, days: 365, quota: "2万条/月",     label: "畅享版 · ¥5,990/年 (充10送2)" },
  pack500_std:    { id: "pack500_std",    tier: "加油包", price: 19.9, days: 0,   quota: "+500 条 永久", label: "加油包 · ¥19.9/500条 (永久有效, 可购1-99包)" },
};

const PLANS_BY_LINE = { weike: PLANS_WEIKE, wecom: PLANS_WECOM, qianniu: PLANS_QIANNIU };
// 兼容别名: 渠道/对账等既有代码引用 PLANS 即个人微信线 (weike)
const PLANS = PLANS_WEIKE;

// ============================== 加油包家族 (按线) ==============================
// bonus=条数, min_tier=可购档位下限。专业包单价低于低档月池时必须按档门禁 (同叮当 v3 买包错档拒)。
const PACK_FAMILY_WEIKE = {
  pack500_std:  { bonus: 500,  min_tier: "std" },
  pack1500_pro: { bonus: 1500, min_tier: "pro" },
  pack5000_unl: { bonus: 5000, min_tier: "unl" },
  // 停售旧包: 存量 PENDING 单补账/激活仍认
  pack700_std:  { bonus: 700,  min_tier: "std" },
  pack3000_pro: { bonus: 3000, min_tier: "pro" },
  pack7500_unl: { bonus: 7500, min_tier: "unl" },
  pack700:      { bonus: 700,  min_tier: "std" }, // 停售兼容: 存量单补账/推荐奖励仍认
};
const PACK_FAMILY_WECOM = {
  pack1000_std:  { bonus: 1000,  min_tier: "std" }, // 免费层特例: 终身限购 1 次 (见 wecomFreePackDecision)
  pack5000_pro:  { bonus: 5000,  min_tier: "pro" },
  pack25000_unl: { bonus: 25000, min_tier: "unl" },
};
const PACK_FAMILY_BY_LINE = { weike: PACK_FAMILY_WEIKE, wecom: PACK_FAMILY_WECOM, qianniu: PACK_FAMILY_WEIKE };
// 兼容别名 (notify/reconcile 存量补账路径用)
const PACK_FAMILY = PACK_FAMILY_WEIKE;

const isPackPlanIn = (linePacks, p) => Object.prototype.hasOwnProperty.call(linePacks || {}, p);

// ============================================================================
// wecom 免费层体验包限购闸 (纯函数, 老板拍板「免费版终身限购 1 次」):
//   入参: plan / curTierKey(normalizeTierKey 结果) / paidCount(该用户 wecom 线 pack1000_std
//         PAID 历史单数) / pendingYoungCount(24h 内 PENDING 单数, 防并发双单双付)
//   返回 null = 放行; 字符串 = 拒单文案。
//   · std 及以上: 不限次 (纯档位门禁, 不走本闸);
//   · free/none/trial: PAID>=1 → 拒; 24h 内有未支付单 → 拒 (防双开两单都付掉);
//     PENDING 尸体单 (超24h) 不拦 —— 对账会把它标 FAILED, 用户随时可重新下单。
// ============================================================================
const WECOM_FREE_PACK_PLAN = "pack1000_std";
function wecomFreePackDecision({ plan, curTierKey, paidCount, pendingYoungCount }) {
  if (plan !== WECOM_FREE_PACK_PLAN) return null;               // 本闸只管体验包
  if (tierRank(normalizeTierKey(curTierKey)) >= tierRank("std")) return null; // 付费档不限次
  if ((Number(paidCount) || 0) >= 1) {
    return "体验加油包为免费版限时福利, 每账号限购 1 次 — 升级标准版及以上后可不限次购买";
  }
  if ((Number(pendingYoungCount) || 0) >= 1) {
    return "已有一笔待支付的体验加油包订单, 请先完成支付, 或 24 小时后再试";
  }
  return null;
}

module.exports = {
  PRODUCT_LINES,
  productLineOf,
  normalizeTierKey,
  TIER_ORDER,
  tierRank,
  PLANS_WEIKE,
  PLANS_WECOM,
  PLANS_QIANNIU,
  PLANS_BY_LINE,
  PLANS,
  PACK_FAMILY_WEIKE,
  PACK_FAMILY_WECOM,
  PACK_FAMILY_BY_LINE,
  PACK_FAMILY,
  isPackPlanIn,
  WECOM_FREE_PACK_PLAN,
  wecomFreePackDecision,
};
