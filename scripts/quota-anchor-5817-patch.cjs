// v5.8.17 (老板 9/14 令 "月额度应按购买时间按月更新, 不是每月1号"):
//   客户端原来自己按自然月推"下月 1 号" —— 账期改成按购买日后这个推算必然是错的
//   (会出现"面板写 10/1, 实际 9/26 刷新")。改成直接用服务端给的 month_reset_ts,
//   服务端没给 (老版本服务端) 就不显示这一行, 不猜。
// 锚点断言式替换: 每处必须恰好命中 1 次, 否则退出不写盘 (App.svelte 5500+ 行, 盲替危险)。
const fs = require("fs");
const path = require("path");

const file = path.join(__dirname, "..", "src", "App.svelte");
let src = fs.readFileSync(file, "utf8");
const before = src.length;

function sub(label, from, to, expect = 1) {
  const n = src.split(from).length - 1;
  if (n !== expect) {
    console.error(`FAIL [${label}] 锚点命中 ${n} 次 (期望 ${expect})`);
    process.exit(1);
  }
  src = src.split(from).join(to);
  console.log(`OK   [${label}]`);
}

// ① 删掉客户端自算的自然月刷新 (账期不再等于自然月)
sub(
  "remove client-side natural-month calc",
  `  /// 云端额度是"北京时间自然月"的月池 + 日池 (服务端 quota.js 按北京时间取月份键),
  /// 故月池刷新时刻 = 下月 1 号 00:00 (北京时间)。这里按北京时间算, 不用本机时区猜。
  function nextCloudMonthResetTs() {
    const bj = new Date(Date.now() + 8 * 3600 * 1000); // UTC 读数即北京墙钟
    const y = bj.getUTCFullYear();
    const m = bj.getUTCMonth();
    return Math.floor((Date.UTC(y, m + 1, 1, 0, 0, 0) - 8 * 3600 * 1000) / 1000);
  }
`,
  `  // v5.8.17: 月池刷新时刻不再由客户端推算 —— 账期已改为"按购买日每月同日刷新"
  //   (服务端 quota.js 以 License.ActivatedAt 为锚点), 客户端按自然月猜必然错。
  //   现在只渲染服务端返回的 month_reset_ts; 服务端没给这一行就不显示 (不猜)。
`,
);

// ② 云端块的"本月额度刷新"行改成读服务端权威值
sub(
  "cloud month reset row uses server value",
  `                <!-- v5.8.16: 原来这里读 quotaDetail.week_reset_ts —— 云端响应里根本没有这个字段
                     (服务端 peek 只回 tier/monthly/month_used/daily/day_used/bonus), 这一行从来没显示过。
                     换成云端真实存在的"月池刷新时刻"(下月 1 号 00:00 北京时间)。 -->
                <div class="quota-row"><span>本月额度刷新</span><b>{fmtResetAt(nextCloudMonthResetTs())}<small class="quota-cap-hint">{fmtResetIn(nextCloudMonthResetTs())}</small></b></div>`,
  `                <!-- v5.8.17: 刷新时刻由服务端算 (month_reset_ts) —— 账期以**购买日**为锚
                     (8/26 买 → 每月 26 号刷新), 客户端不再假设计算。month_anchored 为真时
                     明确标出"按购买日", 免得客户以为还是每月 1 号。 -->
                {#if quotaDetail.month_reset_ts}
                  <div class="quota-row">
                    <span>月额度刷新{quotaDetail.month_anchored ? "（按购买日）" : ""}</span>
                    <b>{fmtResetAt(quotaDetail.month_reset_ts)}<small class="quota-cap-hint">{fmtResetIn(quotaDetail.month_reset_ts)}</small></b>
                  </div>
                {/if}`,
);

fs.writeFileSync(file, src, "utf8");
console.log(`\nPATCH_OK ${before} → ${src.length} bytes`);
