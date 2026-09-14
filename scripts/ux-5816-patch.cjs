// v5.8.16 前端补丁 (老板 9/14 "全部修复优化好"):
//   ① 额度详情: 补"周额度刷新 几月几号几点 (还有 N 天)" + 云端/本机标签说人话 + 云端报错脱敏
//   ② 软件更新: 下载进度 (百分比/已下载/速度/剩余) + 卡死提示 + 手动下载兜底通道
//
// 为什么用脚本改: App.svelte 275KB / 5500+ 行, 直接 Edit 容易错配;
// 这里每处替换都断言"锚点恰好出现 1 次"(少了 = 上游改了, 多了 = 匹配太宽), 失败即退出不写盘。
const fs = require("fs");
const path = require("path");

const file = path.join(__dirname, "..", "src", "App.svelte");
let src = fs.readFileSync(file, "utf8");
const before = src.length;

function sub(label, from, to, expect = 1) {
  const parts = src.split(from);
  const n = parts.length - 1;
  if (n !== expect) {
    console.error(`FAIL [${label}] 锚点命中 ${n} 次 (期望 ${expect})`);
    process.exit(1);
  }
  src = parts.join(to);
  console.log(`OK   [${label}]`);
}

// ─────────────────────────────────────────────────────────────
// ① 额度详情: 显示辅助函数 (插在 quotaPct 之后)
// ─────────────────────────────────────────────────────────────
sub(
  "quota helpers",
  `  function quotaPct(used, cap) {
    if (cap == null || cap === 0) return 0;
    return Math.min(100, Math.round((used / cap) * 100));
  }
`,
  `  function quotaPct(used, cap) {
    if (cap == null || cap === 0) return 0;
    return Math.min(100, Math.round((used / cap) * 100));
  }

  // v5.8.16 (老板 9/14 截图问"没显示什么时间更新周额度，比如几月几号几点"):
  //   本机门禁的周额度是"滚动 7 天"窗口 (首次启用时刻 + 7×24h), 刷新时刻由后端
  //   limits_status 的 week_reset_ts 给出 —— 前端只负责显示成人看得懂的时间。
  function fmtResetAt(ts) {
    if (!ts) return "—";
    const d = new Date(ts * 1000);
    const p = (n) => String(n).padStart(2, "0");
    return \`\${d.getMonth() + 1}月\${d.getDate()}日 \${p(d.getHours())}:\${p(d.getMinutes())}\`;
  }
  /// 距刷新还有多久 —— 超过 1 天给天数 (面板已给精确时刻, 这里只补"还剩多久")
  function fmtResetIn(ts) {
    if (!ts) return "";
    const secs = ts - Math.floor(Date.now() / 1000);
    if (secs <= 0) return "（即将刷新）";
    const days = Math.floor(secs / 86400);
    if (days >= 1) return \`（还有 \${days} 天）\`;
    const hours = Math.floor(secs / 3600);
    if (hours >= 1) return \`（还有 \${hours} 小时）\`;
    return \`（还有 \${Math.max(1, Math.floor(secs / 60))} 分钟）\`;
  }
  /// 云端额度是"北京时间自然月"的月池 + 日池 (服务端 quota.js 按北京时间取月份键),
  /// 故月池刷新时刻 = 下月 1 号 00:00 (北京时间)。这里按北京时间算, 不用本机时区猜。
  function nextCloudMonthResetTs() {
    const bj = new Date(Date.now() + 8 * 3600 * 1000); // UTC 读数即北京墙钟
    const y = bj.getUTCFullYear();
    const m = bj.getUTCMonth();
    return Math.floor((Date.UTC(y, m + 1, 1, 0, 0, 0) - 8 * 3600 * 1000) / 1000);
  }
  /// 云端查询失败说明 → 客户能看懂的话。
  ///   面板是客户会看到的界面, 不能出现 HTTP 401 / jwt expired 这类内部字样 (内容红线);
  ///   原文仍留在 title (鼠标悬停) + runtime.log, 售后再排查。
  function quotaErrText(e) {
    const s = String(e || "");
    if (/401|403|jwt|令牌|登录已过期|unauthorized/i.test(s)) {
      return "云端登录状态已过期，软件正在自动重新登录；本机计数照常，不受影响";
    }
    if (/timeout|timed out|超时|send:/i.test(s)) {
      return "云端暂时连不上（网络超时）；本机计数照常，不受影响";
    }
    return "云端暂时查询不到；本机计数照常，不受影响";
  }
`,
);

// ─────────────────────────────────────────────────────────────
// ② 额度详情 · 云端块: 标签说人话 + 报错脱敏 + 补"本月额度刷新" + 删掉永不显示的坏行
// ─────────────────────────────────────────────────────────────
sub(
  "quota cloud block",
  `            <div class="quota-cloud">
              <div class="quota-cloud-tag">云端账本 · 实时权威 · 按激活日 7 天循环</div>
              {#if quotaDetailLoading && !quotaDetail}
                <div class="quota-panel-hint">云端查询中…</div>
              {:else if quotaDetailErr}
                <div class="quota-panel-hint quota-panel-err">云端查询失败: {quotaDetailErr}</div>
              {:else if quotaDetail?.success}`,
  `            <div class="quota-cloud">
              <!-- v5.8.16: 这句话原来写"按激活日 7 天循环" —— 云端账本根本没有周期循环概念
                   (服务端只有"月池 + 日池", 见 quota.js peek), 7 天循环是本机门禁那边的事。
                   写错会让客户拿两个不同口径的数字自己较劲。 -->
              <div class="quota-cloud-tag">云端账本 · 实时权威 · 按月统计</div>
              {#if quotaDetailLoading && !quotaDetail}
                <div class="quota-panel-hint">云端查询中…</div>
              {:else if quotaDetailErr}
                <div class="quota-panel-hint quota-panel-err" title={quotaDetailErr}>
                  {quotaErrText(quotaDetailErr)}
                  <button class="quota-retry" onclick={openQuotaDetail}>重试</button>
                </div>
              {:else if quotaDetail?.success}`,
);

sub(
  "quota cloud rows",
  `                {#if quotaDetail.daily != null}
                  <div class="quota-row"><span>今日</span><b>{quotaDetail.day_used} / {quotaDetail.daily} 条</b></div>
                {/if}
                {#if quotaDetail.week_reset_ts}
                  <div class="quota-row"><span>下次刷新</span><b>{new Date(quotaDetail.week_reset_ts * 1000).toLocaleString("zh-CN", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" })}</b></div>
                {/if}`,
  `                {#if quotaDetail.daily != null}
                  <div class="quota-row"><span>今日</span><b>{quotaDetail.day_used} / {quotaDetail.daily} 条</b></div>
                {/if}
                <!-- v5.8.16: 原来这里读 quotaDetail.week_reset_ts —— 云端响应里根本没有这个字段
                     (服务端 peek 只回 tier/monthly/month_used/daily/day_used/bonus), 这一行从来没显示过。
                     换成云端真实存在的"月池刷新时刻"(下月 1 号 00:00 北京时间)。 -->
                <div class="quota-row"><span>本月额度刷新</span><b>{fmtResetAt(nextCloudMonthResetTs())}<small class="quota-cap-hint">{fmtResetIn(nextCloudMonthResetTs())}</small></b></div>`,
);

// ─────────────────────────────────────────────────────────────
// ③ 额度详情 · 本机块: 标签 + 周额度刷新时刻 (老板要的就是这一行)
// ─────────────────────────────────────────────────────────────
sub(
  "quota local block",
  `              <div class="quota-local">
                <div class="quota-cloud-tag">本机门禁 · 与云端同步</div>
                <!-- 9/9 老板纠偏: "剩余"是单数概念, 不能渲染成 X/Y 分数 (700/700 看着像已用满);
                     剩余给单值, 上限作小字附注 -->
                <div class="quota-row"><span>本周剩余</span><b>{quota.week_cap ? quota.week_left + " 条" : "∞"}<small class="quota-cap-hint">{quota.week_cap ? \`（上限 \${quota.week_cap} 条）\` : ""}</small></b></div>
                <div class="quota-row"><span>学习字数（已用/上限）</span><b>{quota.learn_chars_used} / {quota.learn_chars_cap} 字</b></div>
              </div>`,
  `              <div class="quota-local">
                <div class="quota-cloud-tag">本机门禁 · 周额度每 7 天滚动刷新</div>
                <!-- 9/9 老板纠偏: "剩余"是单数概念, 不能渲染成 X/Y 分数 (700/700 看着像已用满);
                     剩余给单值, 上限作小字附注 -->
                <div class="quota-row"><span>本周剩余</span><b>{quota.week_cap ? quota.week_left + " 条" : "∞"}<small class="quota-cap-hint">{quota.week_cap ? \`（上限 \${quota.week_cap} 条）\` : ""}</small></b></div>
                <!-- v5.8.16 (老板 9/14 "没显示什么时间更新周额度，比如几月几号几点"):
                     week_reset_ts 是本机门禁的权威刷新时刻 (首次启用 + 7 天), 一直在接口里,
                     只是从来没显示出来 —— 客户因此不知道额度什么时候回来。 -->
                {#if quota.week_cap}
                  <div class="quota-row"><span>周额度刷新</span><b>{fmtResetAt(quota.week_reset_ts)}<small class="quota-cap-hint">{fmtResetIn(quota.week_reset_ts)}</small></b></div>
                {/if}
                <div class="quota-row"><span>学习字数（已用/上限）</span><b>{quota.learn_chars_used} / {quota.learn_chars_cap} 字</b></div>
              </div>`,
);

// ─────────────────────────────────────────────────────────────
// ④ 额度详情: 重试按钮样式 (插在 .quota-panel-err 规则之后)
// ─────────────────────────────────────────────────────────────
sub(
  "quota retry css",
  `  .quota-panel-err {`,
  `  .quota-retry {
    margin-left: 8px;
    padding: 2px 10px;
    border-radius: 6px;
    border: 1px solid color-mix(in srgb, var(--accent) 40%, transparent);
    background: transparent;
    color: var(--accent);
    font-size: 12.5px;
    cursor: pointer;
  }
  .quota-retry:hover { background: color-mix(in srgb, var(--accent) 12%, transparent); }

  .quota-panel-err {`,
);

// ─────────────────────────────────────────────────────────────
// ⑤ 更新弹窗: 下载进度状态 + 事件/轮询兜底 + 卡死判定
// ─────────────────────────────────────────────────────────────
sub(
  "updater state",
  `  let updater = $state({
    state: "idle",
    cachedInfo: null,
    error: "",
    lastCheckAt: "",
  });`,
  `  let updater = $state({
    state: "idle",
    cachedInfo: null,
    error: "",
    lastCheckAt: "",
  });
  // v5.8.16 (老板 9/14 客户反馈"下载很慢一直下载中"):
  //   旧版下载阶段只有一句静态"正在下载安装包…", 客户无法判断是在动还是卡死 ——
  //   现在显示百分比/已下载/速度/剩余, 并在"进度 60 秒不前进"时明说网络可能断了。
  let dlProgress = $state(null);
  let dlLastGot = 0;
  let dlLastMoveAt = 0;
  let dlStalled = $state(false);
  let dlTimer = null;

  function fmtSize(n) {
    if (!n || n <= 0) return "0 KB";
    const mb = 1024 * 1024;
    if (n >= mb * 1024) return (n / (mb * 1024)).toFixed(2) + " GB";
    if (n >= mb) return (n / mb).toFixed(1) + " MB";
    return Math.round(n / 1024) + " KB";
  }
  function fmtSpeed(bps) {
    if (!bps || bps <= 0) return "—";
    return fmtSize(bps) + "/s";
  }
  function fmtEta(secs) {
    if (!secs || secs <= 0) return "—";
    if (secs >= 60) return Math.round(secs / 60) + " 分钟";
    return Math.round(secs) + " 秒";
  }
  /// 进度推送 (后端每 200ms 一帧) —— got 有增长就重置"卡死"计时
  function onUpdaterProgress(p) {
    if (!p) return;
    dlProgress = p;
    if (typeof p.got === "number" && p.got > dlLastGot) {
      dlLastGot = p.got;
      dlLastMoveAt = Date.now();
      dlStalled = false;
    }
    if (p.phase === "failed" && p.msg) updater.error = p.msg;
  }
  /// 轮询兜底: 事件可能早于/晚于弹窗挂载 (或丢帧), 每秒补一次快照
  function startDlWatch() {
    stopDlWatch();
    dlProgress = null;
    dlLastGot = 0;
    dlLastMoveAt = Date.now();
    dlStalled = false;
    dlTimer = setInterval(async () => {
      try {
        const p = await invoke("updater_progress");
        if (p) onUpdaterProgress(p);
      } catch (_) { /* 命令失败不影响下载本身 */ }
      const ph = dlProgress?.phase;
      if (ph === "downloading" && Date.now() - dlLastMoveAt > 60000) dlStalled = true;
      // 下载/校验阶段结束就停轮询 (失败时 updater.state 已回到 idle)
      if (updater.state !== "downloading" && ph !== "downloading" && ph !== "verifying") stopDlWatch();
    }, 1000);
  }
  function stopDlWatch() {
    if (dlTimer) { clearInterval(dlTimer); dlTimer = null; }
  }
  /// 手动下载: 用系统浏览器打开直链 (客户端下载被代理/网络拖住时的兜底)
  async function openManualDownload() {
    const url = updater.cachedInfo?.url;
    if (!url) return;
    try {
      await invoke("open_update_download_url", { url });
    } catch (e) {
      updater.error = "打开浏览器失败，请手动复制地址下载: " + url;
    }
  }`,
);

// ─────────────────────────────────────────────────────────────
// ⑥ startUpdate / checkForUpdate: 起停进度监视
// ─────────────────────────────────────────────────────────────
sub(
  "startUpdate",
  `    updater.state = "downloading";
    updater.error = "";
    try {
      await invoke("updater_download_and_install", { versionInfo: updater.cachedInfo });
      // NSIS 装完会拉起新进程 (带 --update), 当前进程即将被覆盖
      // 给用户一个 Toast 提示即将重启
      settingNote = \`正在升级到 v\${updater.cachedInfo.version}…\\n升级完成后会自动重启。\`;
    } catch (e) {
      updater.error = "升级失败: " + String(e);
      updater.state = "idle";
    }
  }`,
  `    updater.state = "downloading";
    updater.error = "";
    // v5.8.16: 下载全程显示进度 (事件 + 1s 轮询兜底)
    startDlWatch();
    try {
      await invoke("updater_download_and_install", { versionInfo: updater.cachedInfo });
      // NSIS 装完会拉起新进程 (带 --update), 当前进程即将被覆盖
      // 给用户一个 Toast 提示即将重启
      settingNote = \`正在升级到 v\${updater.cachedInfo.version}…\\n升级完成后会自动重启。\`;
    } catch (e) {
      // 后端已把"下载/校验失败"翻译成人话 (含已下载量/建议), 直接展示
      updater.error = String(e);
      updater.state = "idle";
    } finally {
      stopDlWatch();
    }
  }`,
);

// ─────────────────────────────────────────────────────────────
// ⑦ 更新弹窗 UI: 进度条 + 卡死提示 + 手动下载
// ─────────────────────────────────────────────────────────────
sub(
  "update dialog status text",
  `            {#if updater.state === "checking"}
              正在检查…
            {:else if updater.state === "downloading"}
              正在下载安装包…
            {:else if updater.cachedInfo && updater.cachedInfo.version !== appVersion}`,
  `            {#if updater.state === "checking"}
              正在检查…
            {:else if updater.state === "downloading"}
              {dlProgress?.phase === "verifying" ? "正在校验安装包…" : (dlProgress?.total ? \`正在下载 \${Math.round(dlProgress.percent)}%\` : (dlProgress?.got ? \`正在下载 \${fmtSize(dlProgress.got)}\` : "正在下载安装包…"))}
            {:else if updater.cachedInfo && updater.cachedInfo.version !== appVersion}`,
);

sub(
  "update dialog progress row",
  `        {#if updater.state === "downloading"}
          <div class="setting-row">
            <span class="hint">下载完成后会自动安装并重启，新版 v{updater.cachedInfo?.version ?? ""}</span>
          </div>
        {/if}`,
  `        {#if updater.state === "downloading"}
          <div class="setting-row" style="flex-direction:column;align-items:stretch;gap:6px;">
            <!-- v5.8.16: 让客户看见"在动" —— 百分比 + 已下载/总量 + 速度 + 剩余时间 -->
            <div class="dl-bar"><i style={'width:' + (dlProgress?.total ? Math.min(100, dlProgress.percent) : (dlProgress?.phase === "verifying" ? 100 : 0)) + '%'}></i></div>
            <span class="hint">
              {#if dlProgress?.phase === "verifying"}
                下载完成，正在校验安装包…
              {:else if dlProgress?.got}
                已下载 {fmtSize(dlProgress.got)}{dlProgress.total ? \` / \${fmtSize(dlProgress.total)}\` : ""} · 速度 {fmtSpeed(dlProgress.speed_bps)} · 预计剩余 {fmtEta(dlProgress.eta_secs)}
              {:else}
                正在连接下载服务器…
              {/if}
            </span>
            {#if dlStalled}
              <span style="color:#c0392b;font-size:12.5px">
                ⚠ 下载 60 秒没有进展，网络可能已断开。可关闭代理/VPN 后重试，或点下面手动下载。
              </span>
            {/if}
          </div>
        {/if}
        {#if updater.state === "downloading" || updater.error}
          <div class="setting-row">
            <span class="hint">下载慢或失败时，可用浏览器直接下载（支持断点续传）：</span>
            <div class="row" style="display:flex;gap:8px;">
              <button onclick={openManualDownload}>手动下载</button>
              {#if updater.state === "downloading"}
                <button onclick={() => { stopDlWatch(); updater.state = "idle"; }}>停止并稍后</button>
              {/if}
            </div>
          </div>
        {/if}`,
);

// ─────────────────────────────────────────────────────────────
// ⑧ 进度条样式 (插在 .theme-btn 附近不足以定位, 用 .card 前的稳定锚点)
// ─────────────────────────────────────────────────────────────
sub(
  "dl bar css",
  `  .quota-retry {`,
  `  .dl-bar {
    height: 8px;
    border-radius: 4px;
    background: color-mix(in srgb, var(--fg) 12%, transparent);
    overflow: hidden;
  }
  .dl-bar > i {
    display: block;
    height: 100%;
    background: var(--accent);
    transition: width 0.25s linear;
  }

  .quota-retry {`,
);

// ─────────────────────────────────────────────────────────────
// ⑨ 事件监听: 后端 updater-progress → 前端进度
// ─────────────────────────────────────────────────────────────
sub(
  "listen updater-progress",
  `  // 状态事件监听 (后端 emit "bot-status")
  async function initStatus() {`,
  `  // 状态事件监听 (后端 emit "bot-status")
  async function initStatus() {
    // v5.8.16: 下载进度事件 (老板 9/14 客户反馈"一直下载中" —— 让进度实时可见)
    await listenTracked("updater-progress", (e) => onUpdaterProgress(e.payload));`,
);

fs.writeFileSync(file, src, "utf8");
console.log(`\nPATCH_OK ${before} → ${src.length} bytes`);
