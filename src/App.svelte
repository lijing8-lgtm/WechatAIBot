<script>
  // 生产版 UI v5.3 - 暗色模式 + CURRENT FLOW 时间线 + 统计驾驶舱 + 黑名单 + 群聊 @我
  // 老板 8/25 17:45+ 拍板 v5.3/v5.4 全套升级
  // 校准完全后台自动 (老板 17:45+ 拍板: 从用户视线移除)
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { open } from "@tauri-apps/plugin-dialog";
  import { getVersion } from "@tauri-apps/api/app"; // v5.6.0: 关于页用真实版本号
  import { USER_AGREEMENT, PRIVACY_POLICY } from "./legal.js"; // A23
  import { onMount, onDestroy } from "svelte";
  import Icon from "./icons.svelte";
  import wecomQr from "./assets/wecom-qr.png"; // 老板 10/4 令: 帮助+公众号/企微设置位展示官方企业微信客服二维码 (白底垫片保扫码)
  import "./styles/tokens.css";

  // ── v5.5b UI (老板 8/31 10:00 拍板): 单窗口, 不做前后台分离 ──
  // 老板原话: "我们还是做在一个界面, 不需要单独界面了。要与微泡划分界限, 不能太像了。"
  // → 砍掉手机屏面板 (微泡标志性形态) + manager 双窗口, 恢复单窗口侧栏管理界面直出


  // ── 审计 9/28 P1: 全局轻提示 notify — 取代原生 alert (fixed 横幅, ~4s 自动消失, 新提示顶掉旧提示) ──
  let appToast = $state(null); // null | { msg, kind: "ok" | "err" }
  let appToastTimer = null;
  function notify(msg, kind = "ok") {
    appToast = { msg, kind };
    if (appToastTimer) clearTimeout(appToastTimer);
    appToastTimer = setTimeout(() => { appToast = null; appToastTimer = null; }, 4000);
  }

  // ── 核心状态 ──
  let running = $state(false);          // 消息识别是否运行
  let alwaysOnTop = $state(false);     // v5.6: 顶置开关 (手动, 老板 8/31 11:23 拍板: 默认不顶置)
  let sideCollapsed = $state(false);   // v5.7: 侧栏折叠 (true=完全消失, 内容区全宽)

  // v5.7: 完全手动顶置 (老板 11:23 反馈: 默认顶置影响其他工作)
  async function toggleAlwaysOnTop() {
    try {
      const next = !alwaysOnTop;
      const ok = await invoke("set_always_on_top", { on: next });
      alwaysOnTop = !!ok;
    } catch (e) { console.error("[always_on_top] fail:", e); }
  }
  // v5.7: 删除 v5.6 运行时自动顶置的 $effect — 老板不要默认顶置
  // 折叠/展开时同步缩窗口外框 (老板 11:44 反馈: 不是让内容扩展撑满, 而是窗口本身变小)
  // v5.10 (老板 12:45 反馈): 折叠默认 520, minWidth=480 (老板可拖更窄)
  // v5.11 (老板 12:47 反馈): 高度 560 → 700, 让常用页面不出现滚动条 (home 页实测需 539)
  async function toggleSide() {
    sideCollapsed = !sideCollapsed;
    try {
      const w = sideCollapsed ? 520 : 720;
      const h = 700;
      await invoke("set_window_size", { width: w, height: h });
    } catch (e) { console.error("[toggleSide set_window_size] fail:", e); }
  }
  let statusKind = $state("idle");      // working/success/warn/error/idle
  let statusText = $state("正在启动...");
  let wechatOk = $state(false);         // 微信已检测
  let lastCalibOk = $state(false);      // 后台静默校准最近一次成功 (UI 不显示)
  let lastCalibAt = $state(0);          // 上次校准时间戳 (用于状态栏小字)
  let wechatPids = $state([]);
  // MERGE-20261130 阶段3 (老板 11-30 形态令): 双端独立监控开关。
  //   running = 个微线开关 (沿用旧变量, 全部既有消费方零改动);
  //   wcOn/wcAttached = 企微线开关 / 是否已挂上窗口 (monitor_lines 对账);
  //   wxAttached = 个微线是否已挂上窗口 (开关开着但窗口没开 = "等窗口打开", 防假活);
  //   wcBusy = 企微开关请求中 (C14 老板 11-30 令: 禁止同一位置连点两次)。
  let wcOn = $state(false);
  let wcAttached = $state(false);
  let wxAttached = $state(false);
  let wcBusy = $state(false);

  // ── v5.9.88-pre (老板 12-07 令「个微/企微两个卡片, 不需要用哪个可以折叠隐藏」) ──
  //   两档: 折叠=该行压成窄条 (状态徽标仍在, 点「展开」回全行); 隐藏=整行不渲染,
  //   卡片底部留细条一键「显示」。语义 (老板拍板「隐藏线不参与启动」): 总开关全部开始
  //   跳过隐藏线; 隐藏时该行若正监控 → confirm 后先停监控再藏; 隐藏线的状态栏文案/红条
  //   一并静默。两线不可同时隐藏 (至少留一行可见)。纯 UI 偏好走 localStorage
  //   (同 onboard_hidden/theme 先例), 后端与监控状态机零感知。
  function loadLineUi() {
    try {
      const j = JSON.parse(localStorage.getItem("weike_line_ui") || "{}");
      return { wxC: !!j.wxC, wcC: !!j.wcC, wxH: !!j.wxH, wcH: !!j.wcH };
    } catch (_) {
      return { wxC: false, wcC: false, wxH: false, wcH: false };
    }
  }
  let lineUi = $state(loadLineUi());
  function saveLineUi() {
    try { localStorage.setItem("weike_line_ui", JSON.stringify(lineUi)); } catch (_) {}
  }
  function foldLine(k) { lineUi[k] = !lineUi[k]; saveLineUi(); }
  // 应用内确认弹窗 (老板 12-07 实测: 原生 confirm() 在本机构建 WebView2/wry 不弹框、
  //   直接返回 true — 等于没有确认环节。hideLine 的「隐藏监控中行先停再藏」必须有真确认,
  //   故自建 DOM 弹窗, 复用现成 close-overlay/close-dialog 样式。resolve 不进 $state。)
  let confirmBox = $state(null); // { title, message, okLabel }
  let confirmResolve = null;
  function askConfirm(title, message, okLabel = "确定") {
    return new Promise((resolve) => { confirmResolve = resolve; confirmBox = { title, message, okLabel }; });
  }
  function answerConfirm(v) {
    const r = confirmResolve; confirmResolve = null; confirmBox = null; if (r) r(v);
  }
  async function hideLine(which) {
    const other = which === "wx" ? "wc" : "wx";
    if (lineUi[other + "H"]) { notify("至少要保留一行可见 — 请先点卡片下方的「显示」恢复另一行", "err"); return; }
    if (which === "wx" ? running : wcOn) {
      const name = which === "wx" ? "个人微信" : "企业微信";
      if (!(await askConfirm("隐藏" + name, name + "正在监控中。隐藏前需要先停止监控, 是否停止并隐藏?", "停止并隐藏"))) return;
      if (which === "wx") await stopBot(); else await stopWecom();
      // 停不下来 (IPC 失败/连点闸) → 不藏, 免得留下「看不见的线在跑」的僵尸态
      if (which === "wx" ? running : wcOn) return;
    }
    lineUi[which + "H"] = true;
    lineUi[which + "C"] = true; // 将来恢复显示时先以折叠窄条出现, 不突兀跳回全行
    saveLineUi();
  }
  function showLine(which) {
    lineUi[which + "H"] = false;
    saveLineUi();
  }

  // ── v5.3 CURRENT FLOW 时间线 (老板 8/25 17:45+ 拍板) ──
  // 滚动画: 最近 8 条 bot-status 事件
  let flow = $state([]);  // [{time, kind, text, _id}]
  let flowSeq = 0;        // A16(老板 9/3 拍板): each key 用自增唯一 id — 同秒同文本事件会让 keyed each 重复 key 抛异常, 运行总览打不开
  // 2026-12-04 老板令: 人工接待状态机 — 待人工名单 (按联系人, 双线独立)
  //   bossNeededCount 语义从"累计告警条数"改为"当前待人工联系人数" (恢复一位减一位)
  let manualPending = $state([]); // [{line, name, since, preview}]
  const bossNeededCount = $derived(manualPending.length);
  let manualToast = $state(null); // 软件内小弹窗 (新进待人工时浮出): {line, name, preview}
  let manualToastTimer = null;
  let voiceOn = $state(true);     // 语音播报开关 (localStorage 持久化, 默认开 — 老板令: 参考叮当)
  function lineLabel(l) { return l === "wecom" ? "企微" : l === "weixin" ? "个微" : ""; }
  async function refreshManualPending() {
    try { manualPending = await invoke("manual_pending_list"); } catch (_) { /* 后端未升级时静默 */ }
  }
  // 2026-12-04 老板令: 恢复托管前弹总结对话框 — AI 让位期间不知道你们聊了什么,
  //   老板可总结刚说了什么 / 复制对话进去 (注入上下文), 或点「忽略」直接恢复
  let resumeDialog = $state(null); // {line, name, note, holds: []}
  function openResumeDialog(line, name) {
    resumeDialog = { line, name, note: "", holds: [] };
    // 12-04 盘查 P1-8 修复: 传 line 按线过滤让位消息 (旧版双线同名人混显);
    //   回填守卫同时核 line+name (同名人跨线时只认本线那条)。
    invoke("manual_hold_msgs", { line, name })
      .then((v) => { if (resumeDialog && resumeDialog.name === name && resumeDialog.line === line) resumeDialog.holds = v || []; })
      .catch(() => {});
  }
  async function finishResume(note) {
    const d = resumeDialog;
    if (!d) return;
    try { await invoke("manual_pending_resume", { line: d.line, name: d.name, note: note || null }); } catch (_) {}
    resumeDialog = null;
    manualToast = null;
    await refreshManualPending();
  }
  function resumeManual(line, name) { openResumeDialog(line, name); }
  function showManualToast(entry) {
    manualToast = entry;
    if (manualToastTimer) clearTimeout(manualToastTimer);
    manualToastTimer = setTimeout(() => { manualToast = null; }, 12000); // 12s 自动收起 (名单常驻待办区不丢)
  }
  function loadVoicePref() {
    try { voiceOn = localStorage.getItem("weike_voice_manual") !== "0"; } catch (_) {}
  }
  function setVoicePref(v) {
    voiceOn = v;
    try { localStorage.setItem("weike_voice_manual", v ? "1" : "0"); } catch (_) {}
  }
  // 语音播报 (老板 12-04 令: 个微/企微各一句话, 听声即知哪条线; 参考叮当 speakPending)
  function speakManual(line) {
    if (!voiceOn) return;
    try {
      const u = new SpeechSynthesisUtterance(
        line === "wecom" ? "企业微信有用户需要人工接待" : "个人微信有用户需要人工接待"
      );
      u.lang = "zh-CN";
      speechSynthesis.cancel(); // 连发以最新为准 (叮当同款), 不排队复读
      speechSynthesis.speak(u);
    } catch (_) { /* TTS 不可用静默降级 (弹窗+红条仍在) */ }
  }
  // v5.9.10 (老板 9/18 拍板: 取消自动弹出微信窗口 → 改强提醒): 微信被收进托盘时置位,
  //   用户把微信点开后由 wechatOk 轮询自动复位 (wechatOk 为真 = 窗口已可见)。
  let wechatTrayNeeded = $state(false);
  // v5.9.16 (9/20 微信卡登录窗一整天被误喊"点开微信窗口"): "找不到窗口"分两种状态 —
  //   "tray"=真收进托盘 | "login"=微信停在登录页 (登录窗不占任务栏)。后端事件带 payload 区分。
  let trayReason = $state("tray");
  let trayDialog = $state(false);      // 强提醒弹窗
  let trayDialogShown = false;         // 本次托盘态只弹一次 (不反复打断)
  // MERGE-20261130 阶段4-4: 企业微信线同款托盘/登录窗强提醒 (个微既有状态零改动)。
  let wcTrayNeeded = $state(false);
  let wcTrayReason = $state("tray");
  let wcTrayDialog = $state(false);
  let wcTrayDialogShown = false;
  // v5.9.17 (9/20 微信渲染挂死事故: 聊天区白屏十几轮, AI 零读傻转无人知晓):
  //   后端"零读连击≥3轮"推 wechat-render-stuck, 聊天区重新读到东西推 wechat-render-ok 自动撤。
  let wechatRenderStuck = $state(false);
  let renderDialog = $state(false);

  // ── 9/20 老板拍板(排障地基): 最近处理记录 ──
  //   上面的"消息处理记录"是内存事件流 (重启即空)。这里是落库的痕迹 —
  //   "客户说没回"时能翻到: 哪条、什么时候、什么结果、为什么没回。只在排障面板按需拉取。
  let traceRows = $state([]);
  let traceLoading = $state(false);
  async function loadTrace() {
    traceLoading = true;
    try {
      traceRows = await invoke("trace_recent", { limit: 100 });
    } catch (e) {
      traceRows = [];
    }
    traceLoading = false;
  }

  // ── 11/29 (老板令·极简版): 消息处理记录 = 当天每轮一张卡 ──
  //   一张卡 = 过程结果 (已回复/跳过/失败 + 原因) + AI 问答 (可改、可存知识库)。
  //   数据 = 后端 feed_log (当天 msg_trace × history 合并), 滚动即可回看当天历史;
  //   不再单独做 AI 看板页/按钮。
  let feedLog = $state([]);
  let feedLoading = $state(false);
  let feedEditingKey = $state("");
  let feedDraft = $state("");
  let feedBusyKey = $state("");
  let feedNote = $state("");
  let feedRefreshTimer = 0;
  const feedKey = (e, i) => `${e.id}-${e.created_at}-${i}`;
  async function loadFeed() {
    feedLoading = true;
    try {
      feedLog = await invoke("feed_log", { limit: 300 });
    } catch (e) {
      feedLog = [];
    }
    feedLoading = false;
  }
  function scheduleFeedRefresh() {
    clearTimeout(feedRefreshTimer);
    feedRefreshTimer = setTimeout(() => { loadFeed().catch(() => {}); }, 800);
  }
  function feedClock(iso) {
    const d = new Date(iso);
    if (isNaN(d.getTime())) return iso || "";
    const now = new Date();
    const same = d.toDateString() === now.toDateString();
    const t = d.toLocaleTimeString("zh-CN", { hour: "2-digit", minute: "2-digit", hour12: false });
    return same ? `今天 ${t}` : `${d.getMonth() + 1}/${d.getDate()} ${t}`;
  }
  function feedSourceLabel(src) {
    // 12-02 (老板令·黑盒口径): 回复走知识库还是大模型属内部实现, 客户侧一律显示
    //   "AI 回复" —— 每发一条扣一条额度, 不暴露匹配方式 (kb_direct 不再单列"知识库直答")。
    switch (src) {
      case "auto": return "AI 回复";
      case "kb_direct": return "AI 回复";
      case "manual": return "手动";
      case "suggest": return "建议采纳";
      default: return "AI 回复";
    }
  }
  function feedOutcomeLabel(e) {
    switch (e.outcome) {
      case "ok": return e.a ? "已回复" : "已处理";
      case "scheduled_ok": return "定时已发";
      case "scheduled_failed": return "定时失败";
      case "skipped": return "跳过";
      default:
        // 12-02 第三轮: 存量旧行 (后端分类修复前落库) 把名单跳过误标 failed ——
        //   reason 带跳过关键词就按「跳过」显示, 不再冤枉成「失败」(与 feedSkipKind 同判据)
        if (feedSkipKind(e)) return "跳过";
        return "失败";
    }
  }
  // 名单拦下的跳过 → 就地给修复出口 (判据与事件流时代一致: 文案对齐后端 humanize)
  // 12-02 第三轮: 去掉 outcome==="skipped" 硬闸 —— 修复前落库的存量行把"新面孔"等名单跳过
  //   误标成了 failed (DB 行 426 实锤), 硬闸让「让它自动回」按钮直接消失 = 老板"按钮点不了"。
  //   reason 关键词本身就只在名单跳过场景出现, 按 reason 判即可; 成功行 (a 有值) 走另一渲染分支。
  function feedSkipKind(e) {
    if (e.outcome === "ok" || e.outcome === "scheduled_ok") return "";
    const t = String(e.reason || "");
    if (t.indexOf("新面孔") >= 0 || t.indexOf("还没设置自动回复") >= 0 || t.indexOf("不在自动回复名单") >= 0) return "white";
    if (t.indexOf("黑名单") >= 0) return "black";
    return "";
  }
  async function feedCopy(text) {
    try {
      await navigator.clipboard.writeText(text || "");
      feedNote = "已复制";
      setTimeout(() => { if (feedNote === "已复制") feedNote = ""; }, 2000);
    } catch (e) { feedNote = "复制失败, 请手动选中"; }
  }
  function startFeedEdit(e, key) {
    feedEditingKey = key;
    feedDraft = e.a;
    feedNote = "";
  }
  async function saveFeedEdit(e, key) {
    feedBusyKey = key;
    try {
      await invoke("feed_update_reply", { id: e.id, reply: feedDraft });
      feedEditingKey = "";
      feedNote = "已保存修改 (留档用; 想让 AI 以后都这样回, 点「保存并存入知识库」)";
      await loadFeed();
    } catch (e2) { feedNote = "保存失败: " + errText(e2); }
    feedBusyKey = "";
  }
  async function saveFeedEditAndKb(e, key) {
    feedBusyKey = key;
    try {
      await invoke("feed_update_reply", { id: e.id, reply: feedDraft });
      await invoke("feed_save_kb", { q: e.q, a: feedDraft });
      feedEditingKey = "";
      feedNote = "已存进知识库, 以后同类问题按这条回";
      await loadFeed();
      refreshKb().catch(() => {});
    } catch (e2) { feedNote = "保存失败: " + errText(e2); }
    feedBusyKey = "";
  }
  async function saveFeedKb(e, key, text) {
    feedBusyKey = key;
    try {
      await invoke("feed_save_kb", { q: e.q, a: text || e.a });
      feedNote = "已存进知识库, 以后同类问题按这条回";
      refreshKb().catch(() => {});
    } catch (e2) { feedNote = "存知识库失败: " + errText(e2); }
    feedBusyKey = "";
  }

  // ── 11/29 (老板令): 置信度分档 + 一键汇总待确认 ──
  //   老板拍板「把握改置信度」, 参照叮当小宝按**依据**分高/中/低, 不自造小数:
  //   1.0 知识库/关键词直答、0.9 语义缓存复用、0.8 模型临场生成。
  //   "待确认" = 模型临场生成那批 (含老库无档的 0), 一键筛出来改完存知识库。
  let feedOnlyPending = $state(false);
  let feedSummary = $state("");
  let feedSummaryBusy = $state(false);
  function feedConfTier(e) {
    const c = Number(e.confidence || 0);
    if (c <= 0) return "";
    if (c >= 0.95) return "高";
    if (c >= 0.85) return "中";
    return "低";
  }
  function feedConfHint(e) {
    const c = Number(e.confidence || 0);
    if (c >= 0.95) return "知识库/关键词直答, 依据明确";
    if (c >= 0.85) return "复用 7 天内已核对过的答法";
    if (c > 0) return "模型临场生成, 没有知识库依据 — 建议过一眼";
    return "老记录没有置信度档, 建议过一眼";
  }
  function feedNeedsReview(e) {
    const c = Number(e.confidence || 0);
    return !!e.a && (c <= 0 || c < 0.85);
  }
  const feedPendingCount = $derived(feedLog.filter(feedNeedsReview).length);
  const feedStats = $derived.by(() => {
    let replied = 0, skipped = 0, failed = 0;
    for (const e of feedLog) {
      if (e.outcome === "ok" || e.outcome === "scheduled_ok") replied++;
      else if (e.outcome === "skipped") skipped++;
      else failed++;
    }
    return { total: feedLog.length, replied, skipped, failed };
  });
  const feedVisible = $derived(feedOnlyPending ? feedLog.filter(feedNeedsReview) : feedLog);
  async function runFeedSummary() {
    if (feedSummaryBusy) return;
    feedSummaryBusy = true;
    feedSummary = "";
    feedNote = "AI 正在归纳今天的待确认回答…";
    try {
      await invoke("feed_summary");
    } catch (e) {
      feedNote = "汇总失败: " + errText(e);
      feedSummaryBusy = false;
    }
  }

  // ── v5.3 暗色模式 ──
  let theme = $state(localStorage.getItem("theme") || "system"); // light/dark/system
  function applyTheme(t) {
    theme = t;
    if (t === "system") {
      const sysDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
      document.documentElement.setAttribute("data-theme", sysDark ? "dark" : "light");
      localStorage.removeItem("theme");
    } else {
      document.documentElement.setAttribute("data-theme", t);
      localStorage.setItem("theme", t);
    }
  }
  // 老板 18:42 修: Svelte 5 build mode 顶层调用 silent fail — 改用 $effect
  $effect(() => {
    applyTheme(theme);
    // 监听系统主题变化 (theme=system 时)
    const mql = window.matchMedia("(prefers-color-scheme: dark)");
    const handler = () => { if (theme === "system") applyTheme("system"); };
    mql.addEventListener("change", handler);
    return () => mql.removeEventListener("change", handler);
  });

  // ── 最近回复 ──
  // 老板 8/28 07:12+ 拍板: 删 recent 死代码 (有 push 无 render)
  // ── 功能页 ──
  let page = $state("home");            // home / rules / persona / kb / media / whitelist / blacklist / plans / settings / account
  // 老板 8/27 02:30+ 拍板: 帮助弹窗开关
  let showHelp = $state(false);

  // 老板 8/28 07:12+ 拍板: 事件流阶段标签 (后端 BotStage 枚举 → 中文简标签)
  function stageLabel(stage) {
    switch (stage) {
      case "need_boss": return "需人工";
      case "Waiting": return "等待";
      case "MessageReceived": return "收到";
      case "ScreenReading": return "识别";
      case "AiThinking": return "思考";
      case "Replied": return "回复";
      case "Skipped": return "跳过";
      case "ImageSent": return "图片";
      case "FileSent": return "文件";
      case "VoiceSent": return "语音";
      case "VoiceConverting": return "语音转";
      case "WindowTooSmall": return "错误";
      default: return "";
    }
  }
  // 状态横幅语义化: 运行/微信/需人工 三态, 不再拿流水文本当大标题 (老板 9/10: 顶部大卡显示"跳过"=噪音)
  // v5.8.18 (老板 9/14 "到期需要强制停止AI回复"): 到期时"运行中·等待新消息"是误导 ——
  //   软件在跑, 但它不会回任何一条消息。让"到期"优先于运行态显示, 并直接给出下一步动作。
  const licenseExpired = $derived(!!account && !licenseActive);
  const bannerText = $derived(
    licenseExpired ? "套餐已到期 — 自动回复已停止, 续费后自动恢复"
    : !running && !wcOn ? "已停止 — 点「开始接消息」让 AI 上岗"
    : running && !wechatOk ? "运行中 · 微信离线 — 请打开微信并登录"
    : running && !wxAttached ? "运行中 · 微信窗口没找到 — 请点开微信窗口"
    : wcOn && !wcAttached && !lineUi.wcH ? "运行中 · 企业微信窗口没找到 — 请打开企业微信并登录"
    : bossNeededCount > 0 ? `运行中 · ${bossNeededCount} 位联系人待人工接待 — AI 已让位`
    : "运行中 · 等待新消息"
  );
  const bannerKind = $derived(licenseExpired ? "warn" : (!running && !wcOn) ? "idle"
    : ((running && (!wechatOk || !wxAttached)) || (wcOn && !wcAttached && !lineUi.wcH) || bossNeededCount > 0) ? "warn" : "success");
  // 待办: 群聊昵称没配 → 群消息被跳过 (可操作: 直达群聊@设置)
  // 老板 9/10: 点"跳过" = 本次运行不再提示 (重启复位; 只是不想现在配, 不代表永远不配)
  let groupNicknameSkipped = $state(false);
  const needGroupNickname = $derived(running && !String(myNickname || "").trim());
  // 老板 9/10 定稿: 统一待办区 — 只列"需要老板动手的事", 红(立刻)在上黄(注意)在下; 没有事整块消失
  //   触发源: 需人工计数 / 微信离线 / 账号到期≤3天 / 额度将尽(≤10% 或云端 warn)·已用完 / 群昵称未配
  //   正常收发/跳过等日常事件永不进待办 (只进下方处理记录)
  const todoList = $derived.by(() => {
    const list = [];
    // v5.8.18 (老板 9/14 令): 到期 = 自动回复已停止, 属于"立刻要动手"级别, 排最前。
    //   文案必须说清"已经停了", 不能只说"未激活" —— 店主最怕的是以为在正常回复。
    if (licenseExpired) list.push({
      level: "red",
      text: "套餐已到期 — 自动回复已停止, 续费后自动恢复",
      btns: [{ label: "去续费", act: "plans", primary: true }],
    });
    // 2026-12-04 老板令: 待人工按联系人逐条列出 — 老板看到"是谁在哪条线"等着,
    //   人工在微信里回复完, 点「AI 继续接待」恢复; 3 分钟没回 → 客户再来问时 AI 自动接回
    for (const p of manualPending) {
      list.push({
        level: "red",
        text: `${lineLabel(p.line) || "微信"}·${p.name} 需要人工接待 — AI 让位 3 分钟, 超时自动接回`,
        btns: [{ label: "AI 继续接待", act: "resume_manual:" + (p.line || "") + ":" + p.name, primary: true }],
      });
    }
    // v5.9.10 (老板 9/18 拍板): 微信被收进托盘 → AI 找不到窗口, 排最前 (这是"完全不工作"级)
    //   文案必须给可执行动作 (点开微信窗口), 且说清"别点 × 收进托盘"防复发。
    //   v0.3.5 (老板 12-01 令): 最小化也归入此类 (AI 不动最小化窗口) —— 可藏其他软件后面,
    //   不要最小化/收托盘。
    if (running && wechatTrayNeeded) list.push({
      level: "red",
      text: trayReason === "login"
        ? "微信还没登录 — 请在微信窗口点「进入微信」(或手机扫码) 完成登录, 之后会自动继续回复"
        : "微信被最小化或收进托盘了 — AI 找不到微信窗口。请点开微信窗口：放在其他软件后面挡住可以，但不要最小化或收进托盘，之后会自动继续回复",
      btns: [],
    });
    // MERGE-20261130 阶段4-4: 企微收进托盘 = 该线完全不工作, 说到脸上 (同 9/18 个微待遇;
    //   双卡片"等窗口打开"盖不住托盘态 —— 企微窗收托盘后 find_wecom_main_window 仍解析得到,
    //   attached 恒真, 必须靠本事件单独喊)。
    if (wcOn && wcTrayNeeded) list.push({
      level: "red",
      text: wcTrayReason === "login"
        ? "企业微信还没登录 — 请在企业微信窗口扫码登录, 之后会自动继续回复"
        : "企业微信被最小化或收进托盘了 — 找不到企业微信窗口。请点开企业微信窗口：放在其他软件后面挡住可以，但不要最小化或收进托盘，之后会自动继续回复",
      btns: [],
    });
    // v5.9.17: 聊天区持续零读 (微信渲染挂死级, 9/20 白屏事故) — 恢复读到内容后自动消失
    if (running && wechatRenderStuck) list.push({
      level: "red",
      text: "微信聊天区疑似空白 (AI 连续几轮读不到内容) — 建议右下角托盘微信图标右键退出再打开, 恢复后本条自动消失",
      btns: [],
    });
    if (running && !wechatOk) list.push({ level: "red", text: "微信离线 — AI 无法工作, 请打开微信", btns: [] });
    // MERGE 阶段3: 企微开关开着但窗口没挂上 = 该线完全不工作, 说到脸上 (同 9/18 微信托盘待遇)
    if (wcOn && !wcAttached && !lineUi.wcH) list.push({ level: "red", text: "企业微信窗口没找到 — 请打开企业微信并登录, 之后会自动继续回复", btns: [] });
    // v5.9.11 (老板 9/18 拍板 A+B): 语音已开启但虚拟声卡缺失 = 开了个寂寞 (客户实报灰开关场景)。
    //   只在"开着语音"时挂待办 —— 从没用过语音的人不骚扰; 「马上装」直调一键安装, 零跳转。
    if (planAllowsProFeature() && !voiceCable && voiceProfile?.enabled) list.push({
      level: "red",
      text: "语音回复已开启，但虚拟声卡还没装 — 语音发不出去。一键安装即可恢复（VB-CABLE，免费）",
      btns: voicePack
        ? [{ label: "马上装", act: "voice_install", primary: true }, { label: "去设置", act: "voice_settings" }]
        : [{ label: "去设置", act: "voice_settings" }],
    });
    if (licenseActive && account && typeof account.days_left === "number" && account.days_left <= 3) {
      list.push({
        level: "yellow",
        // v5.8.18: 旧文案写"到期后回退体验版" —— 现在到期是**停服**, 不改文案就是骗用户
        text: account.days_left === 0 ? "账号今日到期, 到期后自动回复会停止" : `账号 ${account.days_left} 天后到期, 到期后自动回复会停止`,
        btns: [{ label: "续费", act: "plans", primary: true }],
      });
    }
    if (quota) {
      // 12-02 (老板两令): 周额度取消 → 横幅只看月额度; 用完即停 → 不再写"转基础接待模式",
      //   而是明说"已停止自动回复"并给出路 (加油包/升级/次月刷新)。state 由后端月池闸给出。
      if (quota.state === "blocked") {
        list.push({ level: "red", text: "本月额度已用完, 已停止自动回复 — 买加油包或升级套餐后立即恢复", btns: [{ label: "去充值", act: "plans", primary: true }] });
      } else if (quota.state === "warn" || (quota.month_cap && quota.month_left / quota.month_cap <= 0.1)) {
        list.push({ level: "yellow", text: `本月额度仅剩 ${quota.month_left} 条 (共 ${quota.month_cap})`, btns: [{ label: "升级", act: "plans", primary: true }] });
      }
    }
    if (needGroupNickname && !groupNicknameSkipped) list.push({
      level: "yellow", text: "群聊未配置我的昵称, 群消息会被跳过",
      btns: [{ label: "去设置", act: "group", primary: true }, { label: "跳过", act: "skip_nick", primary: false }],
    });
    return list;
  });
  // 统计卡"平均速度": ms ≥1000 换算成秒 (老板 9/10: 通俗, 商家看"1.8秒"不看"1800ms")
  const avgLatencyText = $derived((stats.today.avg_latency_ms || 0) >= 1000 ? ((stats.today.avg_latency_ms || 0) / 1000).toFixed(1) : String(Math.round(stats.today.avg_latency_ms || 0)));
  const avgLatencyUnit = $derived((stats.today.avg_latency_ms || 0) >= 1000 ? "秒" : "ms");
  function todoAction(act) {
    if (act === "plans") page = "plans";
    else if (act === "group") { page = "whitelist"; listsTab = "group"; }
    else if (act === "skip_nick") groupNicknameSkipped = true;
    // 2026-12-04 老板令: 「AI 继续接待」— 移除该联系人待人工状态, 恢复自动回复
    else if (act.startsWith("resume_manual:")) {
      const rest = act.slice("resume_manual:".length);
      const i = rest.indexOf(":");
      if (i > 0) resumeManual(rest.slice(0, i), rest.slice(i + 1));
    }
    // v5.9.11: 语音声卡两条通道 — 直装 / 跳设置页 (进设置本来就会重读声卡状态)
    else if (act === "voice_install") installVbcable();
    else if (act === "voice_settings") { page = "settings"; loadVoiceMaterial().catch(() => {}); }
  }
  let personas = $state([]);
  // v5.6.0 (9/6 老板反馈): 通用接待人设的对话示例 (从 personas 派生, 默认无示例时为空)
  let weikeGenericExamples = $derived.by(() => {
    const p = personas.find(p => p.id === "pack_common");
    return (p && Array.isArray(p.examples)) ? p.examples : [];
  });
  let activePersona = $state(null);
  let kbGeneral = $state([]);
  let kbAuto = $state([]);
  // A16(老板 9/3): 内置 KB 分组已移除, 资料页 = 行业套包 + AI 建议 + 手动/auto KB
  // 行业套包条目编辑器 (null=收起; {industry, name, entries, note})
  let packEditor = $state(null);
  // v5.6.0 (9/6 老板反馈): 方案卡"看人设"弹层 — 展示精选对话示例, 不空话不泄露 prompt
  // v5.6.1 (老板 9/7 ③): personaExamplesDlg 已删 — 示例并入 packPersonaDlg 弹层展示
  // 行业套包 (kb_pack): 列表完全由 kb_pack_list_available 驱动, 前端不硬编码行业
  let kbPacks = $state([]);                  // PackMeta[] {industry,name,description,entry_count,has_persona,persona_id,persona_name,active}
  let kbPackBusy = $state(false);            // apply/unload 进行中 (按钮禁用态)
  let kbPackNote = $state("");               // 卡片内联提示 (复用 .hint 风格, 项目无全局 toast)
  // A19(老板 9/3 拍板 方案卡模型): 人设是方案的属性
  let kbPackOverrides = $state({});          // {industry -> preset_id} 用户覆盖
  let kbGenericPersona = $state(null);       // 通用基础方案人设 id (null=pack_common, base_common 内置通用接待)
  // 2026-12-03 首屏精简 (老板要求 8 套包太杂): 最常用的 3 个置顶, 其余收进"更多行业"折叠区;
  // 若用户正在用的包落在折叠区, 自动展开并置顶 (老用户不会找不到在用方案)。
  const KB_PACK_CORE = ["ecommerce", "b2b", "onsite"];
  let kbPacksMoreOpen = $state(false);
  let kbPacksCore = $derived([
    ...KB_PACK_CORE.map((x) => kbPacks.find((p) => p.industry === x)).filter(Boolean),
    ...kbPacks.filter((p) => p.active && !KB_PACK_CORE.includes(p.industry)),
  ]);
  let kbPacksMore = $derived(kbPacks.filter((p) => !KB_PACK_CORE.includes(p.industry) && !p.active));
  let kbMoreActive = $derived(kbPacks.some((p) => p.active && !KB_PACK_CORE.includes(p.industry)));
  let packPersonaDlg = $state(null);         // null | {kind:"industry"|"generic", industry?, picking}
  // A13-2: AI 建议 (kb_suggest): 客户问过但知识库未命中的问答对, 采纳后永久进 auto 库
  let kbSuggestions = $state([]);            // Suggestion[] {id,q,a,count,last_seen,status}, 后端按 count 降序
  let adoptingId = $state(null);             // 正在采纳的 id (LLM 生成关键词 3-5s, 期间全部按钮禁用)
  let kbSugNote = $state("");                // AI 建议卡片内联提示 (同 kbPackNote 方式)
  // 资料页手动 KB 输入 (老板 8/27 17:14+ 拍板)
  let kbQInput = $state("");
  let kbAInput = $state("");
  // 12-01 双端: 这条知识的适用范围 — shared(通用) / weixin(仅个人微信) / wecom(仅企业微信)
  let kbScopeInput = $state("shared");
  let kbNote = $state("");
  let mediaItems = $state([]);
  // ── 四功能新增状态 (F1 导出 / F2 KB时效 / F4 冲突) ──
  let exportBusy = $state(false);          // F1: 会话导出进行中
  let exportPath = $state("");             // F1: 导出文件绝对路径 (空=未导出)
  let exportNote = $state("");             // F1: 导出失败提示
  let kbStaleCount = $state(0);            // F2: 超 30 天未核对的 KB 条目数
  let kbStaleBusy = $state(false);
  let kbStaleNote = $state("");
  let kbConflicts = $state([]);            // F4: 待裁决冲突 [{id,new_q,new_a,old_q,old_a,sim}]
  let kbConflictBusyId = $state(null);
  let kbConflictNote = $state("");
  let mediaKindFilter = $state("all");     // 素材分类筛选 all/image/video/file
  // A33 双库: 发送资料库 (客户索要时 AI 自动外发, 不参与学习)
  let sendItems = $state([]);
  let mediaTab = $state("learn");
  let editingSendRef = $state("");
  let sendDescDraft = $state("");
  // v5.6.1 (老板 9/7 ①): 学习进度面板 — 上传学习时窗口看着"卡住", 实为单份解析 10~30s 无反馈
  let learnProgress = $state(null); // {total, done, filename, startedAt, tick}
  let learnTimer = null;
  let learnTick = $state(0);
  // v5.6.1 (老板 9/7 ②): 发送素材上传后 AI 总结场景说明 → 弹窗核实修改
  let sendConfirmItems = $state(null); // null | [{source_ref, filename, desc, suggesting}]
  // ── 聊天 CSV 导入蒸馏 (老板 12-05 拍板两段式②: 导出 exe 只出 CSV, 这里蒸馏成问答对进核对向导) ──
  let csvBusy = $state(false);
  let csvNote = $state("");
  let csvDialog = $state(false);
  let csvSrcPath = $state("");
  let csvSelfNames = $state(""); // 逗号/、分隔, 可填多个 (个人微信名+企微名)
  let csvSessions = $state([]); // SessionStat[] (只含统计, 不含消息原文)
  let csvSelected = $state([]); // 已勾选的会话名
  // 12-07 假死修复: 蒸馏块级进度 (后端 "qa-distill-progress" 事件), {done,total,failed,staged}
  let csvProgress = $state(null);
  // v5.6.0 (老板 9/6 拍板): 资料页三 tab (知识库/学习资料/发送素材); 旧 mediaTab 保留兼容
  let kbTab = $state("library");
  // v5.6.0 (老板 9/6 拍板): 名单页三 tab (白名单/黑名单/群聊@), tab 顺序老板定
  let listsTab = $state("white");
  // ── P2 公众号模块 (9/30 老板令「打包装机我测试」) ──────────────────────────
  //   设置页双 tab; 公众号 tab 只做三件事: 绑定 / 话术config / 知识库勾选发布。
  //   发布勾选态 = 拉云端 GzhKb 比对 (云端唯一真值, 客户端零新增存储);
  //   勾选列表只出 manual 库 (kbGeneral) — auto 学习条目不上云是方案 4.1 隐私红线, UI 层直接不给框。
  let settingsTab = $state("general");
  let gzhTenants = $state([]);
  let gzhSel = $state(0);
  let gzhPubMap = $state({}); // 云端已发布: q -> {id, channels}(取消勾选按 id 删; channels 供状态列显示)
  let gzhShowGuide = $state(false); // 图文教程卡展开态(小白入口, 图=官网 CDN, 断网时文字步骤仍完整)
  let gzhCheckedQ = $state([]); // 数组重赋值触发渲染 (Svelte5 runes 对 Set mutate 不响应)
  let gzhLoading = $state(false);
  let gzhSyncing = $state(false);
  let gzhMsg = $state("");
  let gzhErr = $state("");
  let gzhIndustries = $state([]);
  // v5.9.50 (老板 9/30 令「选填的不要显示」): AppID/AppSecret 全链零消费 (快照不下发, 桥不用) → 从表单删除;
  //   Token 进场即自动生成, 用户实际只剩「名称(自己看) + gh_原始ID(桥的主路由键)」两项要填。
  let gzhBind = $state({ name: "", original_id: "", msg_token: gzhTok32() });
  let gzhCfg = $state({ system_prompt: "", subscribe_text: "", human_keys_text: "", kefu_picurl: "", industry: "" });
  let gzhKwFilter = $state("");
  const gzhCur = $derived(gzhTenants.find((x) => x.id === gzhSel));
  const gzhCbUrl = $derived(gzhCur ? "https://dingdang.asia/wechatbot/gzh/callback/" + (gzhCur.code || "") : "");
  // ── v5.9.50 企业微信-微信客服 接入 (路线A) · v5.9.51 两段式自动绑定 (契约 qy-autobind-20260930 §6) ─
  //   租户分流: refreshGzh 拉一次 gzh_tenants_list, 按 kind 切 gzh/qywx 两组; 选中(gzhSel/qySel)、
  //   已发布映射(gzhPubMap/qyPubMap)、勾选数组(gzhCheckedQ/qyCheckedQ) 各管各的, 互不串。
  //   kind/qy_aes_key 搭 config 对象过 IPC (lib.rs 零改动), gzh.rs 出口摘出提升到 body 顶层。
  //   加载/错误/成功提示复用 gzhLoading/gzhErr/gzhMsg 三个状态 (两 tab 同一次 refreshGzh 全刷)。
  //   两段式 (客户手抄项 3→1, 只剩 Secret): 第一步填 名称+随机 Token/AESKey → save(corpid 留空)
  //   = 云端 pending 建形 (original_id=ww-pending-<code>); 第二步给回调 URL+Token+AESKey 三串去企微
  //   粘贴, 每 5s 重拉 tenants, 该租户 original_id 不再是 ww-pending- 前缀 = 企微已校验并回填真实
  //   企业ID → 露出 Secret + 「完成绑定」(只补 secret, Token/AESKey 留空=保留, 免得误轮换)。
  //   AgentId 全链零消费 (契约 A): 表单/校验/config 三处全删。
  let qyTenants = $state([]);
  let qySel = $state(0);
  let qyPubMap = $state({}); // 同构 gzhPubMap: q -> {id, channels}
  let qyCheckedQ = $state([]);
  let qyShowGuide = $state(false); // 企微教程折叠卡展开态
  let qyStep = $state(1); // 未绑定形态机: 1=第一步建形表单 2=第二步等待企微验证
  let qyBind = $state({ name: "", secret: "", msg_token: gzhTok32(), aes_key: qyAes43() });
  let qyPend = $state(null); // 第一步建出的待验证租户 {id, code, name, msg_token, aes_key}
  let qyPendCorpid = $state(""); // 轮询解出的真实企业ID (非空 = 验证已通过)
  let qyPendSec = $state(""); // 第二步 Secret 输入
  let qyPendSecretSet = $state(false); // 第一步已顺手填过 Secret (列表回显 secret_set)
  let qyPendTicks = $state(0); // 已轮询次数 (≥24 = 120s 未过 → 给排查提示)
  let qyPendTimer = null; // 5s 轮询句柄 (非响应式; onDestroy/完成/取消三处注销)
  let qyCfg = $state({ system_prompt: "", subscribe_text: "", human_keys_text: "", kefu_picurl: "", industry: "" });
  let qySec = $state({ secret: "", msg_token: "", aes_key: "" }); // 编辑态凭据三件套: 留空=保留 (凭据永不回显)
  const qyCur = $derived(qyTenants.find((x) => x.id === qySel));
  const qyCbUrl = $derived(qyCur ? "https://dingdang.asia/wechatbot/gzh/qy/callback/" + (qyCur.code || "") : "");
  const qyPendCbUrl = $derived(qyPend ? "https://dingdang.asia/wechatbot/gzh/qy/callback/" + (qyPend.code || "") : "");
  // pending 判据: 云端已派生 pending 布尔 (契约 §3), 旧云缺该字段时回退前缀判据 — 两判据等价
  function qyIsPending(t) {
    if (!t) return false;
    return typeof t.pending === "boolean" ? t.pending : String(t.original_id || "").startsWith("ww-pending-");
  }
  function gzhTok32() {
    const a = new Uint8Array(16);
    crypto.getRandomValues(a);
    return Array.from(a, (b) => b.toString(16).padStart(2, "0")).join("");
  }
  function qyAes43() {
    // v5.9.50: EncodingAESKey 官方规格 = 43 位 [A-Za-z0-9] (Base64 32字节随机数掐头尾)
    const CH = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    const a = new Uint8Array(43);
    crypto.getRandomValues(a);
    let s = "";
    for (let i = 0; i < 43; i++) s += CH[a[i] % 62];
    return s;
  }
  function gzhToggle(q) {
    gzhCheckedQ = gzhCheckedQ.includes(q) ? gzhCheckedQ.filter((x) => x !== q) : [...gzhCheckedQ, q];
  }
  function qyToggle(q) {
    qyCheckedQ = qyCheckedQ.includes(q) ? qyCheckedQ.filter((x) => x !== q) : [...qyCheckedQ, q];
  }
  function refreshGzhSel(id) { gzhSel = id; refreshGzh(); }
  function refreshQySel(id) { qySel = id; refreshGzh(); }
  function gzhParseCfg(t) {
    let cfg = (t && t.config) || {};
    if (typeof cfg === "string") { try { cfg = JSON.parse(cfg); } catch { cfg = {}; } }
    return cfg;
  }
  async function refreshGzh() {
    gzhLoading = true; gzhMsg = ""; gzhErr = "";
    try {
      const all = await invoke("gzh_tenants_list");
      // v5.9.50: 云端租户行带 kind (旧云缺列视为 gzh — 公众号路径逐字节不变); 两类各选各的
      gzhTenants = all.filter((t) => (t.kind || "gzh") === "gzh");
      qyTenants = all.filter((t) => t.kind === "qywx");
      try { kbGeneral = await invoke("kb_list"); } catch { /* 资料拿不到不挡绑定区 */ }
      if (gzhTenants.length) {
        if (!gzhTenants.some((t) => t.id === gzhSel)) gzhSel = gzhTenants[0].id;
        const t = gzhTenants.find((x) => x.id === gzhSel);
        const cfg = gzhParseCfg(t);
        gzhCfg = {
          system_prompt: cfg.system_prompt || "",
          subscribe_text: cfg.subscribe_text || "",
          human_keys_text: Array.isArray(cfg.human_keys) ? cfg.human_keys.join(",") : "",
          kefu_picurl: cfg.kefu_picurl || "",
          industry: cfg.industry || "",
        };
        const pub = await invoke("gzh_published", { tenantId: gzhSel });
        const m = {};
        (pub || []).forEach((r) => { if (r && r.q) m[r.q] = { id: r.id, channels: r.channels || "gzh" }; });
        gzhPubMap = m;
        // 勾选态=该租户已发布行 channels 含 gzh 的 (企微行在企微租户, 不串; 没发布的不回填勾选)
        gzhCheckedQ = Object.keys(m).filter((q) => String(m[q].channels).split(",").includes("gzh"));
      } else { gzhPubMap = {}; gzhCheckedQ = []; }
      if (qyTenants.length) {
        if (!qyTenants.some((t) => t.id === qySel)) qySel = qyTenants[0].id;
        const t = qyTenants.find((x) => x.id === qySel);
        const cfg = gzhParseCfg(t);
        qyCfg = {
          system_prompt: cfg.system_prompt || "",
          subscribe_text: cfg.subscribe_text || "",
          human_keys_text: Array.isArray(cfg.human_keys) ? cfg.human_keys.join(",") : "",
          kefu_picurl: cfg.kefu_picurl || "",
          industry: cfg.industry || "",
        };
        qySec = { secret: "", msg_token: "", aes_key: "" }; // 凭据永不回显, 每次刷新清空
        const pub = await invoke("gzh_published", { tenantId: qySel });
        const mq = {};
        (pub || []).forEach((r) => { if (r && r.q) mq[r.q] = { id: r.id, channels: r.channels || "qywx" }; });
        qyPubMap = mq;
        qyCheckedQ = Object.keys(mq).filter((q) => String(mq[q].channels).split(",").includes("qywx"));
      } else { qyPubMap = {}; qyCheckedQ = []; }
      try { gzhIndustries = await invoke("gzh_industries"); } catch { gzhIndustries = []; }
    } catch (e) {
      gzhErr = String(e);
    }
    gzhLoading = false;
  }
  // v5.9.52 免登录跳网页控制台 (老板批准: 公众号/企业微信配置收敛网页端, 软件这两页保留绑定 + 一键跳):
  //   auth 签发一次性票 (90s/单用) → 系统浏览器打开服务端下发的完整 URL (#t= 票走 hash, 不发给服务器)。
  //   票拿不到 (云端旧版/断网) 就开不带票的控制台 —— 网页端有完整账密登录, 不把人挡在门外。
  let gzhJumping = $state(false);
  async function gzhOpenConsole() {
    gzhJumping = true;
    const webUrl = "https://dingdang.asia/microai/gzh/";
    try {
      const r = await invoke("gzh_web_ticket");
      await invoke("open_update_download_url", { url: r.url || webUrl });
    } catch {
      try {
        await invoke("open_update_download_url", { url: webUrl });
        gzhMsg = "已打开网页控制台 — 免登录跳转暂不可用，请用手机号 + 密码登录";
      } catch (e) { gzhErr = String(e); }
    }
    gzhJumping = false;
  }
  async function gzhBindSave() {
    gzhErr = "";
    const n = gzhBind.name.trim(), oid = gzhBind.original_id.trim(), tk = gzhBind.msg_token.trim();
    if (!n) { gzhErr = "请填写公众号名称"; return; }
    if (!/^gh_[A-Za-z0-9_-]{6,64}$/.test(oid)) { gzhErr = "原始ID须为 gh_ 开头 (公众号后台「账号详情」可查)"; return; }
    if (tk.length < 8 || tk.length > 64 || /[\u4e00-\u9fff]/.test(tk)) { gzhErr = "消息 Token 须 8~64 位且不含中文 (开发者平台只接受 ASCII)"; return; }
    try {
      await invoke("gzh_tenant_save", { id: null, name: n, originalId: oid, msgToken: tk, appid: "", appsecret: "", config: {} });
      gzhBind = { name: "", original_id: "", msg_token: gzhTok32() };
      await refreshGzh();
    } catch (e) { gzhErr = String(e); }
  }
  async function gzhCfgSave() {
    const t = gzhCur; if (!t) return;
    gzhErr = "";
    const cfg = {
      ...gzhParseCfg(t),
      system_prompt: gzhCfg.system_prompt,
      subscribe_text: gzhCfg.subscribe_text,
      human_keys: gzhCfg.human_keys_text.split(/[,，;；、\s]+/).filter(Boolean),
      kefu_picurl: gzhCfg.kefu_picurl.trim(),
      industry: gzhCfg.industry,
    };
    try {
      // msg_token/appsecret 传空 = 保留云端原值 (auth「空=保留」语义, 客户端不回显客户凭据)
      await invoke("gzh_tenant_save", { id: t.id, name: t.name || "", originalId: t.original_id || "", msgToken: "", appid: "", appsecret: "", config: cfg });
      gzhMsg = "话术配置已保存，云端 ≤5 分钟生效";
      await refreshGzh();
    } catch (e) { gzhErr = String(e); }
  }
  async function gzhDoSync() {
    gzhErr = "";
    // v5.9.50 双列 diff: 每个已绑定租户各算各的 adds/removeIds, adds 带各自 channels;
    //   同一条两边都勾 = 两个租户各推一份, 互不合并 (GzhKb 本就按租户分行)。
    const jobs = [];
    if (gzhCur) {
      const checked = new Set(gzhCheckedQ);
      const adds = (kbGeneral || [])
        .filter((e) => checked.has(e.q))
        .map((e) => ({ q: e.q, a: e.a, keywords: e.keywords, channels: "gzh" }));
      const removeIds = [];
      for (const [q, row] of Object.entries(gzhPubMap)) if (!checked.has(q) && row && typeof row.id === "number") removeIds.push(row.id);
      if (adds.length || removeIds.length) jobs.push({ tenantId: gzhSel, adds, removeIds });
    }
    if (qyCur) {
      const checked = new Set(qyCheckedQ);
      const adds = (kbGeneral || [])
        .filter((e) => checked.has(e.q))
        .map((e) => ({ q: e.q, a: e.a, keywords: e.keywords, channels: "qywx" }));
      const removeIds = [];
      for (const [q, row] of Object.entries(qyPubMap)) if (!checked.has(q) && row && typeof row.id === "number") removeIds.push(row.id);
      if (adds.length || removeIds.length) jobs.push({ tenantId: qySel, adds, removeIds });
    }
    if (!jobs.length) { gzhMsg = "没有需要发布的改动"; return; }
    gzhSyncing = true; gzhMsg = "";
    let ins = 0, rep = 0, del = 0;
    try {
      for (const j of jobs) {
        const r = await invoke("gzh_kb_sync", { tenantId: j.tenantId, entries: j.adds, removeIds: j.removeIds });
        ins += Number(r.inserted) || 0; rep += Number(r.replaced) || 0; del += Number(r.deleted) || 0;
      }
      gzhMsg = `发布完成: 新增 ${ins} · 更新 ${rep} · 撤回 ${del} — 云端 ≤5 分钟生效`;
      await refreshGzh();
    } catch (e) { gzhErr = String(e); }
    gzhSyncing = false;
  }
  async function gzhDeleteTenant() {
    const t = gzhCur; if (!t) return;
    if (!confirm(`解绑公众号「${(t.name || "").replace(/"/g, "'")}」? 已发布到云端的知识条目将同时删除。`)) return;
    try { await invoke("gzh_tenant_delete", { id: t.id }); await refreshGzh(); } catch (e) { gzhErr = String(e); }
  }
  // ── v5.9.51 企业微信 两段式自动绑定 (契约 §6): 建形 / 轮询验证 / 补 Secret 完成 ──────────
  //   kind/qy_aes_key 放进 config = IPC 搭车通道 (lib.rs 零改动, 命令签名 7 参数不变);
  //   gzh.rs build_save_body 把这两个键摘出 config 提升到 body 顶层, 并顺带清掉 qy_agentid 残留。
  function qyStopPendPoll() {
    if (qyPendTimer) { clearInterval(qyPendTimer); qyPendTimer = null; }
  }
  function qyStartPendPoll() {
    qyStopPendPoll();
    qyPendTicks = 0;
    qyPendTimer = setInterval(qyPendTick, 5000); // 5s 一拉 (契约 §6.2 轮询节奏)
    qyPendTick(); // 进场即探一次: 列表可能已回填完 (或第一步 save 回来即已识别)
  }
  async function qyPendTick() {
    if (!qyPend) { qyStopPendPoll(); return; }
    let all = [];
    try { all = (await invoke("gzh_tenants_list")) || []; } catch { return; } // 网络抖动不中止等待
    const t = all.find((x) => x.id === qyPend.id);
    if (!t) { // 待验证租户在别处被解绑 → 回第一步重填
      qyStopPendPoll(); qyStep = 1; qyPend = null; qyPendCorpid = "";
      gzhErr = "待验证的企业微信租户已不存在，请重新发起绑定";
      return;
    }
    qyTenants = all.filter((x) => x.kind === "qywx"); // 顺手同步列表 (管理卡徽标/继续配置按钮用)
    qyPendSecretSet = !!t.secret_set;
    if (qyIsPending(t)) {
      qyPendTicks++; // 仍带 ww-pending- 前缀 = 企微还没来验 (或校验没过)
      return;
    }
    qyPendCorpid = String(t.original_id || ""); // 企微 GET 校验通过, 云端已回填真实 corpid
    qyStopPendPoll(); // 结果不可逆, 停了省调用
  }
  async function qyBindSave() {
    // 第一步: 名称 + 随机 Token/AESKey (Secret 选填, 可稍后) → corpid 留空 = pending 建形
    gzhErr = "";
    const n = qyBind.name.trim(), sec = qyBind.secret.trim(), tk = qyBind.msg_token.trim(), ak = qyBind.aes_key.trim();
    if (!n) { gzhErr = "请填写企业名称（自己看的，如：XX公司客服）"; return; }
    if (sec && sec.length < 16) { gzhErr = "应用 Secret 太短 — 请复制完整串，或留空稍后再填"; return; }
    if (tk.length < 8 || tk.length > 64 || /[\u4e00-\u9fff]/.test(tk)) { gzhErr = "消息 Token 须 8~64 位且不含中文 (企微 API 接收只接受 ASCII)"; return; }
    if (!/^[A-Za-z0-9]{43}$/.test(ak)) { gzhErr = "EncodingAESKey 须为 43 位字母数字（直接点「随机生成」即可）"; return; }
    try {
      const r = await invoke("gzh_tenant_save", {
        id: null, name: n, originalId: "", msgToken: tk, appid: "", appsecret: sec,
        config: { kind: "qywx", qy_aes_key: ak }, // originalId 空 → 云端自造 ww-pending-<code>
      });
      qyPend = {
        id: Number(r.id), code: String(r.code || String(r.callback_url || "").split("/").pop() || ""),
        name: n, msg_token: tk, aes_key: ak,
      };
      qyPendCorpid = ""; qyPendSec = ""; qyPendSecretSet = !!sec;
      qyBind = { name: "", secret: "", msg_token: gzhTok32(), aes_key: qyAes43() }; // 下次绑定用新随机串
      qyStep = 2;
      await refreshGzh(); // 管理卡/发布卡数据就位 (pending 租户照常可配话术与勾选知识)
      qyStartPendPoll();
    } catch (e) { gzhErr = String(e); }
  }
  async function qyFinishBind() {
    // 第二步收尾: 只补 Secret —— msg_token/qy_aes_key 留空 (= 云端保留原值, 不重发免得误轮换),
    //   config 只带 kind 保路由, 不带第一步凭据 (主控 9/30 补令)。
    if (!qyPend) { qyStep = 1; return; }
    gzhErr = "";
    const sec = qyPendSec.trim();
    if (!sec && !qyPendSecretSet) { gzhErr = "请填写应用 Secret（企微自建应用详情页「获取」后复制）"; return; }
    if (sec && sec.length < 16) { gzhErr = "应用 Secret 太短 — 请从自建应用详情页复制完整串"; return; }
    try {
      await invoke("gzh_tenant_save", {
        id: qyPend.id, name: qyPend.name, originalId: qyPendCorpid, msgToken: "", appid: "",
        appsecret: sec, config: { kind: "qywx" },
      });
      qyStopPendPoll();
      gzhMsg = "企业微信绑定完成，云端 ≤5 分钟生效 — 勾知识条目发布即可接待";
      qyStep = 1; qyPend = null; qyPendCorpid = ""; qyPendSec = "";
      await refreshGzh(); // 回已绑定管理态
    } catch (e) { gzhErr = String(e); }
  }
  function qyAbortPend() { // 取消等待: 租户留在列表里 (管理卡标「待验证」), 之后可「继续配置」回来
    qyStopPendPoll();
    qyStep = 1; qyPend = null; qyPendCorpid = ""; qyPendSec = "";
    refreshGzh();
  }
  function qyResumePend(t) {
    // 恢复路径: 从管理卡点「继续配置」回第二步 (凭据不回显, 只给回调地址)
    if (!t) return;
    qyPend = { id: Number(t.id), code: String(t.code || ""), name: t.name || "", msg_token: "", aes_key: "" };
    qyPendCorpid = qyIsPending(t) ? "" : String(t.original_id || "");
    qyPendSec = ""; qyPendSecretSet = !!t.secret_set;
    qyStep = 2;
    qyStartPendPoll();
  }
  async function qyCfgSave() {
    const t = qyCur; if (!t) return;
    gzhErr = "";
    const aes = qySec.aes_key.trim(), tk = qySec.msg_token.trim(), sec = qySec.secret.trim();
    if (aes && !/^[A-Za-z0-9]{43}$/.test(aes)) { gzhErr = "EncodingAESKey 须恰为 43 位字母数字（留空=保留原值）"; return; }
    if (tk && (tk.length < 8 || tk.length > 64 || /[\u4e00-\u9fff]/.test(tk))) { gzhErr = "消息 Token 须 8~64 位且不含中文（留空=保留原值）"; return; }
    const cfg = {
      ...gzhParseCfg(t), // 保住云端既有话术键 (存量残留 qy_agentid 由 gzh.rs 出口摘除, 不再落云)
      system_prompt: qyCfg.system_prompt,
      subscribe_text: qyCfg.subscribe_text,
      human_keys: qyCfg.human_keys_text.split(/[,，;；、\s]+/).filter(Boolean),
      kefu_picurl: qyCfg.kefu_picurl.trim(),
      industry: qyCfg.industry,
      kind: "qywx", // 更新也必须带 kind, 免得云端把租户降级回公众号
      qy_aes_key: aes, // 空=保留 (与 msg_token/appsecret「空=保留」同语义)
    };
    try {
      // msg_token/appsecret 留空=保留云端原值 (客户端永不回显客户凭据)
      await invoke("gzh_tenant_save", { id: t.id, name: t.name || "", originalId: t.original_id || "", msgToken: tk, appid: "", appsecret: sec, config: cfg });
      gzhMsg = "企业微信话术配置已保存，云端 ≤5 分钟生效";
      await refreshGzh();
    } catch (e) { gzhErr = String(e); }
  }
  async function qyDeleteTenant() {
    const t = qyCur; if (!t) return;
    if (!confirm(`解绑企业微信「${(t.name || "").replace(/"/g, "'")}」? 已发布到云端的知识条目将同时删除。`)) return;
    try { await invoke("gzh_tenant_delete", { id: t.id }); await refreshGzh(); } catch (e) { gzhErr = String(e); }
  }
  // v5.9.30: 首页事件流里点过「让它自动回/不回复它」的会话 → 该行原地变回执, 不再悬着报错
  let fixedChats = $state({});
  // v5.6.0 (老板 9/6 拍板): 关于页读真实版本号 (getVersion)
  // v5.8.8 (9/13 审计 P2): 兜底值原为硬编码 "5.6.0" —— getVersion() 一旦失败, 关于页会
  //   显示 5.6.0 (与实际 5.8.x 不符), 与云端版本的"已是最新"比较也会拿错值。
  //   改成空串 = "版本未知": 显示侧与比较侧都按未知处理, 绝不冒充某个具体版本号。
  let appVersion = $state("");
  // 9/21 降级事故修复: 横幅/更新按钮只认"真新版" — version.json 落后本地时 (如 5.9.19 已装、
  //   云端还挂 5.9.18), 旧判据 `version !== appVersion` 会把旧版当"发现新版"展示, 一点「立即更新」
  //   就把新装版覆盖回旧版 (老板机 10:49 实锤: 5.9.19 装完 26 分钟被拖回 5.9.18)。
  function verParts(v) {
    return String(v || "").split(/[^\d]+/).filter(Boolean).map(Number);
  }
  function isRemoteNewer(remote, local) {
    const r = verParts(remote), l = verParts(local);
    if (!r.length || !l.length) return false; // 解析不出 → 宁可不显示更新入口
    for (let i = 0; i < Math.max(r.length, l.length); i++) {
      const a = r[i] || 0, b = l[i] || 0;
      if (a !== b) return a > b;
    }
    return false;
  }

  // 终审 9/22: 后端原始错误串 (文件路径/os error/HTTP 状态) 不直接见客户 — 分类翻人话。
  //   原文照进 console 供排障。已是人话的后端文案 (不含技术标记) 原样保留不丢信息,
  //   所以后端已翻译的错误也可以放心走这里。
  function errText(e) {
    const s = String(e ?? "");
    console.error("[err]", s);
    const technical = /timeout|timed?\s*out|network|sending request|connect|dns|temporary failure|os error|\bread\b|\bwrite\b|\.json|HTTP \d|status code|\b40[0-9]\b|\b429\b|\b50[0-9]\b|token|license|panic|utf-?8|invalid|refused|proxy/i;
    if (!technical.test(s)) return s; // 后端已人话化 (如"授权码错误") → 原样
    if (/timeout|timed?\s*out|network|sending request|connect|dns|temporary failure|refused|proxy/i.test(s))
      return "网络异常，请检查网络后重试";
    if (/\.json|\bread\b|\bwrite\b|os error|拒绝写入|access denied/i.test(s))
      return "本机文件读写失败，请重启软件再试；仍失败请联系技术支持";
    if (/\b401\b|token|未登录|登录已过期/i.test(s)) return "登录已过期，请重新登录";
    if (/\b402\b|license|到期|续费/i.test(s)) return "服务已到期，续费后恢复使用";
    if (/\b429\b|too many|频繁/i.test(s)) return "操作太频繁，请稍等一会再试";
    return "操作失败，请重试；多次失败请联系技术支持";
  }
  // A29: 事实卡核对向导 (pending = 从上传资料提取、待商家逐条盖章的原子事实卡)
  let pendingCards = $state([]);
  let factBusyId = $state("");   // 正在确认/编辑的卡 id (按钮 busy)
  let factEditing = $state(null); // {id, topic, attr, value} 行内编辑草稿
  let factNote = $state("");
  let factSourceFilter = $state(""); // 卡顿修复(12-06): 待核对来源筛选 (""=全部来源)
  let factExpanded = $state({});     // 卡顿修复(12-06): 每组「显示更多」展开态 (ref -> true)

  // P1-7 (12-04 双线拆档): 名单按线各存一份缓存。listLine = 名单页当前查看/编辑的线;
  //   wlByLine/blByLine 两线全量缓存 (事件流「让它自动回」按事件归属线读写, 与页面当前线无关)。
  let listLine = $state("weixin");
  let wlByLine = $state({ weixin: [], wecom: [] });
  let blByLine = $state({ weixin: [], wecom: [] });
  const whitelist = $derived(wlByLine[listLine] || []);
  const blacklist = $derived(blByLine[listLine] || []);
  let whitelistInput = $state("");
  let listNote = $state(""); // 9/21: 名单页内联反馈 — settingNote 只在设置页渲染, 名单页点保存/添加原本毫无可见反馈

  // ═══ v5.8.11 (老板 9/13 拍板"做"): 首启三步引导 + 空名单静默失效告警 ═══
  //   为什么必须有: 「严格白名单模式」默认开着, 而名单初始为空 → 新客户装完直接点"开始运行"
  //   会**一个客户都不回** (全部按"不在自动回复名单"跳过), 界面上不报错, 观感就是"软件是坏的"。
  //   所以 ①空名单告警常驻 (不可忽略) ②三步卡片做完即自动消失, 也可手动"不再提示"。
  let onboardHidden = $state(localStorage.getItem("onboard_hidden") === "1");
  function onboardState() {
    // P1-7: 双线拆档 — 任一线有白名单即算"名单已配" (首启引导不分线);
    //   wlEmptyBoth = 两线都空 (首页静默失效告警用: 严格模式下两线都没人 = 一个都不回)
    const wlAny = ["weixin", "wecom"].some((l) => Array.isArray(wlByLine[l]) && wlByLine[l].length > 0);
    const wlOk = wlAny;
    const wlEmptyBoth = !wlAny;
    const personaOk = !!activePersona || (Array.isArray(kbPacks) && kbPacks.some((p) => p.active));
    const kbOk =
      ((Array.isArray(kbGeneral) ? kbGeneral.length : 0) +
        (Array.isArray(kbAuto) ? kbAuto.length : 0)) > 0;
    return { wlOk, wlEmptyBoth, personaOk, kbOk, done: wlOk && personaOk && kbOk };
  }
  function hideOnboard() {
    onboardHidden = true;
    try { localStorage.setItem("onboard_hidden", "1"); } catch (_) {}
  }
  // A40: 词库坐标检索 (embedding) — 资料页状态显示 + 测试问题面板
  let embedIndexedCount = $state(null);  // null=加载中
  // v5.9.37 (老板拍板 3): 词库同步进度 — 登录后后台批量回填, 显示"同步中 (不影响使用)"
  //   把"像卡死的等待"变成"看得到的进度"。同步在后台线程, 回复全程不受影响。
  let kbSync = $state(null);  // null=没在同步 | {done,total,finished}
  let kbSyncJustDone = $state(false); // 完成后短暂显示"已就绪"再收掉
  // 9/9 老板拍板: 规则页"测试输入演练"卡删除, dryRun* 状态与 runDryRun 一并清理
  // 9/28 审计P2: 词库调试面板 (v5.6.1 已拆卡) 的两个死函数及配套检索测试/重建状态一并删除
  //   loadEmbedCount/embedIndexedCount 保留 (后台自动同步仍展示)
  async function loadEmbedCount() {
    try {
      embedIndexedCount = await invoke("kb_embed_count");
    } catch (e) { embedIndexedCount = 0; }
  }
  // 资料页打开时加载索引数 (kb_ready 事件后)
  // A41: KB 命中热力图 (后端返回 [[q, count],...] 按 count 降序, 随 5s stats 轮询自动更新)
  let kbHitPairs = $derived((stats.today.kb_hit_map || []).slice());
  let kbHitMax = $derived(kbHitPairs.length > 0 ? kbHitPairs[0][1] : 1);
  // v5.3 黑名单 (老板 17:45+ 拍板) — P1-7: 缓存并入 blByLine (见 whitelist 声明处)
  let blacklistInput = $state("");

  // v3.1 老板 8/28 拍"完整全部执行并检验": 联系人会话画像
  // 9/20 手动挡: AI 画像改可编辑草稿流 — profileAiInput 是弹窗打开时的快照,
  //   30s 轮询/后端都不再能改它, 只有老板点保存才落盘 (弹窗开着时轮询也暂停)。
  let profiles = $state([]);
  let profileEditing = $state(null);  // 当前编辑的画像 chat_id
  let profileUserInput = $state(""); // 老板补充内容编辑框
  let profileAiInput = $state("");   // AI 画像编辑框 (生成草稿也落在这里, 保存才生效)
  let profileGenerating = $state(false); // 草稿生成中 (按钮禁用, 防连点重复烧配额)
  let profileNote = $state("");

  // v5.18 (老板 8/31 18:35+ 拍板): 联系人菜单项 - 手动添加/编辑联系人
  let contactCreating = $state(false);
  let contactNewId = $state("");
  let contactNewLine = $state("weixin"); // P1-5 (12-04): 新建联系人归属线 (wechat:{line}:{name})
  let contactNewProfile = $state("");
  let contactNote = $state("");

  async function saveNewContact() {
    const id = contactNewId.trim();
    if (!id) { contactNote = "请输入联系人名称"; return; }
    try {
      // P1-5: 键必须带线段, 否则引擎按 wechat:{line}:{name} 取画像时命不中 (孤儿档案)
      await invoke("profile_set_user", { chatId: chatIdForLine(contactNewLine, id), userProfile: contactNewProfile.trim() });
      contactNote = `已添加: ${id}`;
      contactCreating = false;
      contactNewId = "";
      contactNewLine = "weixin";
      contactNewProfile = "";
      refreshProfiles();
    } catch (e) { contactNote = "保存失败: " + errText(e); }
  }

  function editContact(p) {
    profileEditing = p.chat_id;
    profileUserInput = p.user_profile || "";
    profileAiInput = p.ai_profile || "";
    profileNote = "";
  }

  async function deleteContact(chatId) {
    if (!confirm(`确认删除联系人 "${personName(chatId)}" 的画像?`)) return;
    try {
      await invoke("profile_delete", { chatId });
      contactNote = `已删除: ${chatId}`;
      refreshProfiles();
    } catch (e) { contactNote = "删除失败: " + errText(e); }
  }

  // v3.1: 用户自定义人设编辑器
  let personaEditing = $state(null);  // null | {id, name, scene, description, system_prompt, is_builtin, nickname, gender, birthday, hometown, _copy?}
  let personaNote = $state("");
  function openPersonaEditor(p, applyPack) {
    // v5.6.0 (9/6 老板拍板): 人设身份 4 字段 — 姓名/性别/生日/籍贯, 用户可编辑; 旧数据补空串
    personaEditing = { nickname: "", gender: "", birthday: "", hometown: "", ...p, _applyPack: applyPack || null };
    personaNote = "";
  }

  // A18(老板 9/3 拍板): 新建人设不再空白, 预填通用客服 5 段底稿, 用户在其上修改
  // A26(老板 9/3 拍板 A+B): 底稿随人设拟人化重写 — 去"AI客服"自称/转人工/30秒回复/
  //   每条必反问等机器味写法, 与 persona.json 新 weike_ai 口径一致; 标点语气词细则不写(代码层统一注入)
  const PERSONA_TEMPLATE = `## 身份
你是店里的接待, 帮老板看着微信、接待客户咨询。你不代表任何特定品牌, 也不做销售, 就是帮忙传个话、把事情说清楚。

## 已知信息 (产品硬知识, 优先直接用, 不用现查)
- 发货: 一般 24 小时内发货, 急件可以备注
- 价格: 客户问价就说价格表发您了看下, 不报具体数字
- 在吗、打招呼: 回一句在呢, 您说
- 资料库里有答案的按资料库说; 库里没有的说"这个我确认下回您准信"
- 不知道、没写明、没法核的, 一概不编

## 开场白识别
- 客户只发"你好/在吗"这种 → 短回一句引导就行, 比如在呢您说什么事; 不长篇, 不主动推销, 等他讲需求
- 客户已经说了具体事, 就别再客套, 直接办事

## 风格
- 短句优先, 一两句能说清就不用三句
- 礼貌但不过度热情, 不主动拉家常
- 反问看情况: 客户说得清楚就直接答, 缺关键信息才问一句, 不用每条都带问句
- 同一话题答过的不重复, 只补新信息
- 客户没回, 不连着催

## 策略
- 资料库有答案的直接用
- 没把握的别硬答, "我核一下回您准信""得问下店里才能定""我确认了给您答复"轮着说别复读
- 议价不答应也不硬拒: 这个我做不了主, 帮您跟老板说下, 回您准信
- 实在答不准的就稳一句"我确认下回您准信"然后不再展开, 心里有数, 老板私下会接手

## 边界
- 不发 emoji、不编产品信息、不答应降价
- 政治、宗教、看病问诊, 一律不接
- 投诉不争辩不解释, 先应下"您说的我记下了", 稳住对话

## 执行
- 每轮三选一: 问个信息、给个答案、做个动作(备注、留货), 客户没问的少说
- 同一条内容不发两遍
`;

  function newPersona(applyPack) {
    personaEditing = {
      id: "user_" + Date.now().toString(36),
      name: "我的客服人设",
      scene: "自定义",
      icon: "sparkles",
      description: "基于通用客服底稿修改",
      system_prompt: PERSONA_TEMPLATE,
      is_builtin: false,
      nickname: "", gender: "", birthday: "", hometown: "",
      _applyPack: applyPack || null,
    };
    personaNote = "";
  }

  // A18(老板 9/3 拍板): 复制任意人设(内置/行业套包)为自定义底稿 — "在已有基础上改"
  function copyPersona(p, applyPack) {
    personaEditing = {
      nickname: "", gender: "", birthday: "", hometown: "",  // v5.6.0: 身份 4 字段兜底
      ...p,
      id: "user_" + Date.now().toString(36),
      name: p.name + "·副本",
      is_builtin: false,
      _copy: true,
      _applyPack: applyPack || null,
    };
    personaNote = "";
  }

  async function savePersonaEditor() {
    if (!personaEditing) return;
    try {
      const saved = await invoke("persona_save_custom", { preset: personaEditing });
      personaNote = "已保存";
      // A19: 从方案卡人设弹层进入的编辑, 保存后自动应用为该方案的人设
      if (personaEditing._applyPack) {
        try {
          if (personaEditing._applyPack === "generic") {
            await invoke("kb_pack_set_generic_persona", { presetId: saved.id });
          } else {
            await invoke("kb_pack_set_persona", { industry: personaEditing._applyPack, presetId: saved.id });
          }
          personaNote = "已保存并应用为方案人设";
          await loadKbPacks();
        } catch (e2) {
          personaNote = "已保存, 应用为方案人设失败: " + errText(e2);
        }
      }
      await loadPersonas();
      personaEditing = null;
    } catch (e) { personaNote = "保存失败: " + errText(e); }
  }
  async function deletePersona(id) {
    if (!confirm("确认删除这个人设?")) return;
    try {
      await invoke("persona_delete_custom", { id });
      await loadPersonas();
    } catch (e) { notify("删除失败: " + errText(e), "err"); }
  }

  // A22(老板 9/3): A18 的前端尺寸恢复已删除 — 它和后端 apply_saved_geom (config.json.window_geom)
  //   双写打架, 造成启动"先太大后对"的闪烁。尺寸记忆完全由后端负责 (Moved/Resized 事件 800ms 防抖保存)。

  // v5.3.3 规则系统 (老板 17:41 拍板: 关键词/严格白名单/时段 三块)
// P12-A/B (老板 8/30 18:59 拍板): 之前只存 localStorage, 后端 reply_pipeline 不知道, 用户配了不生效
//   修法: 同步到 data/rules.json, 后端直接读 (rules.rs RULES 全局, 命中关键词跳 LLM)
// v5.14 (老板 8/31 16:56+ 拍板): 修"$state(loadRules())"返回 Promise 的 bug
//   原代码把 async 函数直接传给 $state(), rules 是 Promise 不是配置 → rules.keyword.enabled 永远 undefined
//   三个 switch 按钮全部按不动! 改为先 default 初始化, 再 $effect 异步加载覆盖
// P2-12 (12-04 盘查修复): 规则按线拆档 —— 后端 rules.rs 早有 RULES_WECOM 双档
//   (pipeline 按 round_target 读), 但界面之前永远只配 rules.json (个微)。
//   rulesByLine 两线全量缓存; rulesLine = 规则页当前线; rules = 当前线视图 (规则页绑定)。
//   名单页 strict 卡 / 画像胶囊 / 首页告警按各自语境线取 rulesByLine[...]。
  let rulesByLine = $state({ weixin: defaultRules(), wecom: defaultRules() });
  let rulesLine = $state("weixin");
  const rules = $derived(rulesByLine[rulesLine] || defaultRules());
  function rulesFor(line) { return rulesByLine[line] || defaultRules(); }
  let newKw = $state("");
  let newReply = $state("");
  let rulesLoaded = $state(false);
  let rulesNote = $state(""); // 终审 9/22: 规则保存失败内联告警 (失败静默=又一个"以为存了实际没存")
  function defaultRules() {
    return {
      keyword: { enabled: false, entries: [] },
      strict_whitelist: true,    // v5.6.0 (9/6 老板拍板): 默认开, 仅对白名单联系人自动回复
      time_window: { enabled: false, start: "09:00", end: "22:00" },
      // A43 砍价让利授权: v5.39.2 老板 9/11 拍板整体删除 (让利话术用户在知识库自行配置)
    };
  }
  async function loadRules() {
    // 优先从后端 rules.json / rules_wecom.json 加载 (后端 reply_pipeline 直接读)
    const out = { weixin: null, wecom: null };
    for (const line of ["weixin", "wecom"]) {
      try {
        const cfg = await invoke("rules_get", { target: line });
        out[line] = cfg || defaultRules();
      } catch (e) {
        if (line === "weixin") {
          // 后端失败回退到 localStorage (向后兼容老用户; 企微档无历史 localStorage)
          try {
            const saved = JSON.parse(localStorage.getItem("wechat_ai_rules") || "null");
            if (saved) {
              out.weixin = {
                keyword: saved.keyword || { enabled: false, entries: [] },
                strict_whitelist: saved.strictWhitelist ?? saved.strict_whitelist ?? true,
                time_window: saved.timeWindow || { enabled: false, start: "09:00", end: "22:00" },
              };
              continue;
            }
          } catch (_) {}
        }
        out[line] = defaultRules();
      }
    }
    return out;
  }

  // v5.14: 异步加载覆盖默认 rules (只在第一次执行)
  $effect(() => {
    if (rulesLoaded) return;
    loadRules().then(r => {
      rulesByLine = r;
      rulesLoaded = true;
    }).catch(() => { rulesLoaded = true; });
  });

  // M2: 额度轮询 (60s) — 横幅/仪表盘/套餐页共用
  let quota = $state(null);
  async function refreshQuota() {
    try {
      const q = await invoke("limits_status");
      quota = q;
      if (q?.state === "blocked" && !q.block_ack) invoke("limits_ack", { kind: "block" });
    } catch (e) { console.log("[limits] fail:", e); }
  }

  // 老板 9/6 需求: 额度改专门按钮, 点开看详情 — 云端实时账本 (权威) + 本机说明 (12-02 周额度已取消)
  let quotaDetailOpen = $state(false);
  let quotaDetail = $state(null);
  let quotaDetailLoading = $state(false);
  let quotaDetailErr = $state("");
  async function openQuotaDetail() {
    quotaDetailOpen = true;
    quotaDetailLoading = true;
    quotaDetailErr = "";
    try {
      quotaDetail = await invoke("cloud_quota_fetch");
      // v5.6.1 (9/7 截图纠偏): 打开面板即拉一次本机账本, "本机门禁"立刻与云端同口径,
      //   不用等 30 分钟的 tick (否则显示 700/700 与云端 33/700 对不上)
      quota = await invoke("limits_status");
    } catch (e) {
      quotaDetailErr = errText(e);
    }
    quotaDetailLoading = false;
  }
  function quotaPct(used, cap) {
    if (cap == null || cap === 0) return 0;
    return Math.min(100, Math.round((used / cap) * 100));
  }

  // v5.8.16 (老板 9/14 截图问"没显示什么时间更新额度，比如几月几号几点"):
  //   刷新时刻由后端 limits_status 给出 (12-02 周额度取消后只剩月额度 month_reset_ts),
  //   前端只负责把 unix 时间戳显示成人看得懂的"几月几号几点 + 还有几天"。
  function fmtResetAt(ts) {
    if (!ts) return "—";
    const d = new Date(ts * 1000);
    const p = (n) => String(n).padStart(2, "0");
    return `${d.getMonth() + 1}月${d.getDate()}日 ${p(d.getHours())}:${p(d.getMinutes())}`;
  }
  /// 距刷新还有多久 —— 超过 1 天给天数 (面板已给精确时刻, 这里只补"还剩多久")
  function fmtResetIn(ts) {
    if (!ts) return "";
    const secs = ts - Math.floor(Date.now() / 1000);
    if (secs <= 0) return "（即将刷新）";
    const days = Math.floor(secs / 86400);
    if (days >= 1) return `（还有 ${days} 天）`;
    const hours = Math.floor(secs / 3600);
    if (hours >= 1) return `（还有 ${hours} 小时）`;
    return `（还有 ${Math.max(1, Math.floor(secs / 60))} 分钟）`;
  }
  // v5.8.17: 月池刷新时刻不再由客户端推算 —— 账期已改为"按购买日每月同日刷新"
  //   (服务端 quota.js 以 License.ActivatedAt 为锚点), 客户端按自然月猜必然错。
  //   现在只渲染服务端返回的 month_reset_ts; 服务端没给这一行就不显示 (不猜)。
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
  $effect(() => {
    refreshQuota();
    const t = setInterval(refreshQuota, 60000);
    return () => clearInterval(t);
  });
  // P2-12: 名单页严格模式开关 — 直接写该线档案再保存 (bind: 到 derived 视图成员在 Svelte5 不可靠)
  function setStrict(line, val) {
    const r = rulesByLine[line];
    if (!r) return;
    r.strict_whitelist = val;
    rulesByLine = { ...rulesByLine, [line]: r };
    saveRules();
  }

  async function saveRules() {
    // A27: 时段输入可能被用户清空 (time input 允许清空), 空串发给后端会触发
    // 混乱的窗口判断, 前端这里直接回填默认值, 与后端 rules.rs 的空串回退双保险
    if (!rules.time_window.start) { rules.time_window.start = "09:00"; }
    if (!rules.time_window.end)   { rules.time_window.end   = "22:00"; }
    try {
      // P2-12: 按规则页当前线落盘 (rules.json / rules_wecom.json)
      await invoke("rules_save", { rulesCfg: rules, target: rulesLine });
      rulesNote = ""; // 成功清掉旧告警
    } catch (e) {
      // 失败回退到 localStorage (防止后端宕机时配置丢失; 仅个微档 — 企微无历史 localStorage)
      if (rulesLine === "weixin") {
        try { localStorage.setItem("wechat_ai_rules", JSON.stringify(rules)); } catch (_) {}
      }
      // 终审 9/22: 保存失败必须可见 — 否则"以为存了实际没存", 重启后时段/关键词"自己消失"
      rulesNote = errText(e) + "（本次改动暂存本机，重启软件后需重新保存）";
    }
  }
  function addKeyword() {
    const kw = newKw.trim(); const reply = newReply.trim();
    if (!kw || !reply) return;
    rules.keyword.entries = [...rules.keyword.entries, { kw, reply }];
    newKw = ""; newReply = "";
    saveRules();
  }
  function removeKeyword(idx) {
    rules.keyword.entries = rules.keyword.entries.filter((_, i) => i !== idx);
    saveRules();
  }
  // v5.9.84 (老板拍板 3 档接待模式选择器, 替换原隐晦"自动发送 开/关"):
  //   "full_auto" = 全托管 (自动发, 遇退赔/拿不准不停答让位/弹窗);
  //   "collab"    = 人机协作 (默认: 自动发, 遇退赔/拿不准停答 3 分钟并弹窗通知老板);
  //   "draft"     = 人工草稿 (打进微信输入框不按回车, 等过目按回车; 资料/语音仍自动发)。
  //   状态以后端 settings::reply_mode 为权威, 进主页/设置页重读, 落盘失败立即拨回 (5.9.21 假开关教训)。
  const REPLY_MODES = [
    { id: "full_auto", label: "全托管" },
    { id: "collab", label: "人机协作" },
    { id: "draft", label: "人工草稿" },
  ];
  let replyMode = $state("collab");
  function refreshReplyMode() {
    invoke("get_reply_mode").then(v => {
      if (v === "full_auto" || v === "collab" || v === "draft") replyMode = v;
    }).catch(() => {});
  }
  $effect(() => {
    if (page !== "settings" && page !== "home") return;
    refreshReplyMode();
  });
  function setReplyMode(mode) {
    if (mode !== "full_auto" && mode !== "collab" && mode !== "draft") return;
    const prev = replyMode;
    replyMode = mode; // 乐观更新
    invoke("set_reply_mode", { mode }).catch(() => {
      replyMode = prev; // 后端落盘失败 → 拨回, 界面绝不骗人 (开关说谎 = 5.9.21 老病根)
    });
  }

  // 12-04 老板拍板「拆条做成开关 (目的为了拟人) + 界面注明计费不变」: 真开关三件套 —
  //   后端 settings::split_bubbles 为权威态, 拨动走 set_split_bubbles 落盘 config.json,
  //   进规则页强制重读防丢态 (autoSend/replyPace 同款教训)。默认关 = 一问一答单条直发最快;
  //   开 = 25~90 字回复拆 2 条气泡连发更像真人。计费不变: 回答 1 个问题只扣 1 条。
  let splitBubbles = $state(false);
  $effect(() => {
    if (page !== "rules" || !rulesLoaded) return;
    invoke("get_split_bubbles").then(v => { splitBubbles = !!v; }).catch(() => {});
  });
  function setSplitBubbles(on) {
    const prev = splitBubbles;
    splitBubbles = on; // 乐观更新
    invoke("set_split_bubbles", { on }).catch(() => {
      splitBubbles = prev; // 后端落盘失败 → 拨回, 界面绝不骗人 (5.9.21 假开关老病根)
    });
  }

  // 老板 9/8 拍板: 快递查询 = 专业版/畅享版专属; 标准版/体验版点击 → 提示升级
  // 档位口径与后端 limits.rs tier_name 一致 (quota.tier 来自 limits_status)
  function planAllowsProFeature() {
    const t = quota?.tier;
    return t === "专业版" || t === "畅享版";
  }
  function requirePro(featureName) {
    if (planAllowsProFeature()) return true;
    const go = confirm(`${featureName}为专业版 / 畅享版专属功能。\n\n当前账号: ${quota?.tier || "标准版"}。是否前往升级？`);
    if (go) page = "plans";
    return false;
  }
  // v5.3 我的昵称 (群聊@检测用)
  let myNickname = $state("");
  let uploadBusy = $state(false);
  let uploadNote = $state("");

  // ── 设置 ──
  // 终审 9/22: autoSend/groupMentionOnly 两个假开关已删 (不连后端不落盘, 界面改如实说明)
  let settingNote = $state("");

  // ── v5.9.0 (老板 9/16 拍板): 声音复刻「录制我的声音」──
  //   设计三路 (老板拍板原话"这个设计非常好"):
  //     主路径 电脑录音窗 (实时音量条 + 不合格当场提示重录)
  //     备选   扫码手机录制 (ECS 中转, 录完自动回传)
  //     兜底   「已有录音？选择文件上传」
  //   素材质量是"AI 味"的真根因: 老板那条素材 30% 静音 + 电平低 18dB, 换多少引擎都没用,
  //   所以这里把"录的时候就知道够不够"做成产品能力, 而不是等生成完再返工。
  let voiceDlg = $state(false);        // 录制弹窗开关
  let voiceStage = $state("intro");    // intro | recording | result
  let voiceMics = $state([]);          // 可用麦克风列表
  let voiceMic = $state("");           // 当前选中的麦克风
  let voiceSt = $state(null);          // 实时状态 (音量/时长/判定)
  let voiceQuality = $state(null);     // 结果质量报告
  let voiceNote = $state("");          // 错误/提示文案
  let voiceMaterial = $state(null);    // 已有素材回显
  let voiceBusy = $state(false);
  let voiceProfile = $state(null);     // {enabled, voice, cloned_voice_id, voice_name}
  let voiceCable = $state(true);       // 虚拟声卡可用
  let voicePack = $state(false);       // v5.9.11: 安装包是否随带 VB-CABLE 驱动 (完整安装包才有; 热更通道不带 → 隐藏一键安装)
  let voiceInstalling = $state(false); // 一键安装进行中 (UAC 确认+装驱动十几秒, 防连点)
  let voicePreset = $state("qwen-audio-3.0-tts-plus-longlanghongmo");  // 预设音色下拉 (v5.9.2 起 plus 基础音色, 默认虹沫·温柔亲和)
  let voiceQr = $state(null);          // {sid, url, qr_data_uri}
  let voiceQrState = $state("idle");   // idle | waiting | ready | expired | error
  let voiceQrError = $state("");
  let voiceQrTimer = null;
  // v5.9.1 根修: 此变量此前只赋值未声明 → closeVoiceDlg 一读就抛 ReferenceError,
  //   voiceDlg=false 永远执行不到 = 「完成」点了没反应 + 弹窗关不掉 (老板 9/17 实测)
  let voicePollTimer = null;
  let voiceEnableConfirm = $state(false); // v5.9.1 (老板 9/17 要求): 开语音前先告知 1条=3条额度
  // v5.9.2 (老板 9/17 要求): 微信窗口太小 → 强提醒弹窗 (窗口小的时候整轮中止, 界面却显示"等待消息中")
  let winTooSmallPopup = $state(false);
  let winTooSmallMsg = $state("");
  let winTooSmallActive = $state(false); // 常驻横幅: 窗口太小期间界面显示"没在工作", 消灭假活
  let winTooSmallShownAt = 0; // 前端闸: 同一症状 10 分钟只弹一次 (后端已有 5s 节流)
  // v5.9.3 (老板 9/17 拍板, UAC 治理): 拟人输入引擎 — 运行期绝不自动弹管理员,
  //   启用只走用户显式操作 (设置页按钮 / 安装完成说明窗)。缺引擎时发送走粘贴兜底。
  let imeStatus = $state(null);   // {profile_ok, com_ok} ← ime_status 命令
  let imeDlg = $state(false);     // 说明窗
  let imeBusy = $state(false);
  let imeNote = $state("");
  // v5.9.6 (老板 9/17 拍板): 天气查询 — 城市存在 config.json, 高德 key 在云端 (客户端零密钥)
  let weatherCity = $state("");
  let weatherCityInput = $state("");
  let weatherBusy = $state(false);
  let weatherNote = $state("");
  let weatherNoteOk = $state(false);
  // v5.9.2 (老板 9/17 拍板): 音色扩到 8 个 = 2 男 6 女, 全部走 Qwen-Audio-3.0-TTS-Plus
  //   官方**基础音色** (无需登记, 云端直接可合成; 已逐个实测 HTTP 200)。
  //   老板原话: "如果只有1男1女声音, 那么就只需要显示2个按钮。另外, 不一定需要客服声音,
  //   模型如果有更多音色, 你可以都放进来, 让用户选择。" → 选日常拟人场景, 不限于客服腔。
  //   标签用"名字 · 声音特点", 让客户不试听也能大致选对。
  const VOICE_PRESETS = [
    { id: "qwen-audio-3.0-tts-plus-longlanghongmo", label: "虹沫 · 温柔亲和(女)" },
    { id: "qwen-audio-3.0-tts-plus-longlanquancheng", label: "泉澄 · 贴心温暖(女)" },
    { id: "qwen-audio-3.0-tts-plus-longjunhuixia", label: "辉霞 · 自然亲切(女)" },
    { id: "qwen-audio-3.0-tts-plus-longlangxiwei", label: "溪薇 · 温婉成熟(女)" },
    { id: "qwen-audio-3.0-tts-plus-longtongxuxian", label: "旭弦 · 活泼灵动(女)" },
    { id: "qwen-audio-3.0-tts-plus-longshuocanmu", label: "璨暮 · 青春朝气(女)" },
    { id: "qwen-audio-3.0-tts-plus-longyanzhihui", label: "芷晖 · 温润磁性(男)" },
    { id: "qwen-audio-3.0-tts-plus-longlanyufu", label: "煜芙 · 温柔亲和(男)" },
  ];

  // 扫码手机录制: 生成二维码 → 2.5s 轮询 → 手机录完自动取回并跑处理链
  async function startVoiceQr() {
    voiceBusy = true; voiceQrError = ""; voiceQrState = "idle";
    try {
      voiceQr = await invoke("voice_qr_create");
      voiceQrState = "waiting";
      if (voiceQrTimer) clearInterval(voiceQrTimer);
      voiceQrTimer = setInterval(async () => {
        try {
          const r = await invoke("voice_qr_poll", { sid: voiceQr.sid });
          if (r.ready) {
            stopVoiceQrPoll();
            voiceQrState = "ready";
            const rr = await invoke("voice_material_info"); // 处理链已产出 my_voice.wav
            voiceMaterial = rr;
            voiceQuality = r.quality;
            voiceStage = "result";
            await loadVoiceMaterial();
          } else if (r.expired) {
            stopVoiceQrPoll();
            voiceQrState = "expired";
          }
        } catch (e) {
          stopVoiceQrPoll();
          voiceQrState = "error";
          voiceQrError = errText(e);
        }
      }, 2500);
    } catch (e) {
      voiceQrError = errText(e);
      voiceQrState = "error";
    } finally { voiceBusy = false; }
  }
  function stopVoiceQrPoll() {
    if (voiceQrTimer) { clearInterval(voiceQrTimer); voiceQrTimer = null; }
  }

  async function loadVoiceMaterial() {
    try { voiceMaterial = await invoke("voice_material_info"); } catch { voiceMaterial = { has_material: false }; }
    try { voiceProfile = await invoke("voice_profile_get"); } catch { voiceProfile = null; }
    try { voiceCable = await invoke("voice_cable_available"); } catch { voiceCable = false; }
    try { voicePack = await invoke("vbcable_pack_present"); } catch { voicePack = false; }
    if (voiceProfile && VOICE_PRESETS.some(p => p.id === voiceProfile.voice)) voicePreset = voiceProfile.voice;
    loadImeStatus(); // v5.9.3: 拟人输入引擎状态 (顺带这个已有多处刷新时机走)
    loadWeatherCity(); // v5.9.6: 天气城市回填 (同上)
  }
  // v5.9.11 (客户实报"语音开关灰着点不动"): 虚拟声卡检测原本只在启动跑一次 ——
  //   客户装完 VB-Cable 必须重启软件才认, 否则开关永远灰着 (客户以为软件坏了)。
  //   这里给一个显式重检入口, 装完点一下即可, 不用重启。
  async function recheckVoiceCable() {
    voiceNote = "";
    try {
      voiceCable = await invoke("voice_cable_available");
      voiceNote = voiceCable
        ? "已检测到虚拟声卡，现在可以打开语音回复了。"
        : "还是没检测到。请确认 VB-Cable 已安装完成（安装后可能需要重启一次电脑），再点「重新检测」。";
    } catch (e) {
      voiceCable = false;
      voiceNote = "检测失败: " + errText(e);
    }
  }
  // v5.9.11 (老板 9/18 拍板 A+B): VB-CABLE 随软件一键安装。驱动安装必须管理员 ——
  //   这是**用户点了这个按钮之后**才可能弹 UAC (v5.9.3 铁律禁的是运行链自弹, 点按钮=明确授权,
  //   与拟人输入引擎 --ime-enable 同模式)。后端内部: 直装被拒才提权子进程, 全程零 GUI。
  async function installVbcable() {
    if (voiceInstalling) return;
    voiceInstalling = true;
    voiceNote = "正在安装语音声卡：稍等片刻会弹一次管理员确认，请点『是』。";
    try {
      const msg = await invoke("install_vbcable");
      voiceNote = msg;
      pushFlow("success", "语音声卡", msg.replace(/\*\*/g, ""));
      voiceCable = await invoke("voice_cable_available").catch(() => voiceCable);
    } catch (e) {
      voiceNote = errText(e);
      pushFlow("error", "语音声卡", errText(e));
    } finally {
      voiceInstalling = false;
    }
  }
  async function loadImeStatus() {
    try { imeStatus = await invoke("ime_status"); } catch { imeStatus = null; }
    // v5.9.7 (老板 9/17 客户实报): 引擎没启用 → 主页提示一次 (7 天内点过"暂不"就不再打扰,
    //   但要保证每个新客户装完都能看见 —— 否则回复全走粘贴方式, 客户并不知道可以更好)
    // v5.9.36 (老板 9/26 拍板): "如果自己会修, 那么还要横幅文案干什么" — 删掉
    //   "未装载→催重启"横幅。5.9.35 起三链自愈 (启动30s补条目/发送中自愈/输入法切换
    //   自动装载), 客户什么都不用做; 常显横幅只会把客户吓去白重启一次。
    //   只保留**需要客户动手**的提示: 从没授权 (一键启用的 UAC 必须人点);
    //   真的走了粘贴通道时一次性提醒 (InputEngineOff 事件, 见 status 监听)。
    try {
      if (imeStatus && imeStatus.profile_ok === false) {
        const until = Number(localStorage.getItem("imeBannerSnoozeUntil") || 0);
        if (Date.now() > until) { imeBannerKind = "enable"; imeBannerOn = true; }
      } else if (imeStatus && imeStatus.profile_ok === true) {
        // 已授权: 无论装载与否都不弹横幅 (未装载由自愈链处理, 装载本身有过程)
        imeBannerOn = false;
      }
    } catch (_) { /* localStorage 不可用就算了, 不影响主流程 */ }
  }
  /// 点"暂不" = 7 天内不再主动提示 (仍然会在真的走了粘贴通道时提示一次)
  function snoozeImeBanner() {
    imeBannerOn = false;
    try { localStorage.setItem("imeBannerSnoozeUntil", String(Date.now() + 7 * 86400000)); } catch (_) {}
  }

  // ══ v5.9.6 天气 (老板 9/17 拍板) ══
  async function loadWeatherCity() {
    try {
      weatherCity = await invoke("weather_get_city");
      weatherCityInput = weatherCity || "";
    } catch { weatherCity = ""; }
  }
  async function saveWeatherCity() {
    weatherBusy = true; weatherNote = "";
    try {
      await invoke("weather_set_city", { city: (weatherCityInput || "").trim() });
      weatherCity = (weatherCityInput || "").trim();
      weatherNote = weatherCity ? `已保存：${weatherCity}` : "已清空（天气功能关闭）";
      weatherNoteOk = true;
    } catch (e) { weatherNote = errText(e); weatherNoteOk = false; }
    finally { weatherBusy = false; }
  }
  async function testWeather() {
    weatherBusy = true; weatherNote = "查询中…"; weatherNoteOk = false;
    try {
      const t = await invoke("weather_test", { offset: 0 });
      weatherNote = t; weatherNoteOk = true;
    } catch (e) { weatherNote = errText(e); weatherNoteOk = false; }
    finally { weatherBusy = false; }
  }
  // v5.9.7 (老板 9/17 客户实报): 引擎未启用 → 主页常驻横幅 + 一键启用 (不用去翻设置页找按钮)
  let imeBannerOn = $state(false);
  let imeBannerMsg = $state("");
  // v5.9.36: 只剩一种形态 — "enable"=从没授权(补那唯一一次 UAC)。
  //   "restart"形态 (授权过但没装载→催重启) 已随自愈链删除 (老板 9/26 拍板)。
  let imeBannerKind = $state("enable");
  async function quickEnableIme() {
    imeBusy = true;
    imeBannerMsg = "";
    try {
      const r = await invoke("ime_enable");
      imeBannerMsg = r === "enabled" ? "已启用 ✓ 之后请勿在 Windows 设置里删除/停用「微客输入法」" : "此前已启用 ✓";
      await loadImeStatus();
      // v5.9.36: 启用后不再看"装载与否" — 自愈链接管 (启动30s补条目, 装载随下次
      //   输入法切换发生), 横幅使命 (求授权) 已完成, 收掉。
      imeBannerOn = false;
    } catch (e) {
      // 取消 UAC / 提权被拒 = 用户选择, 说人话, 不吓人
      imeBannerMsg = "未完成授权。软件会继续用「逐字键入」正常回复；想启用随时点「一键启用」。";
    } finally { imeBusy = false; }
  }
  // v5.9.3 (老板 9/17 拍板): 用户显式点「启用」才请求一次管理员 (运行期唯一 UAC 入口)
  async function enableIme() {
    imeBusy = true; imeNote = "";
    try {
      const r = await invoke("ime_enable");
      imeNote = r === "enabled" ? "已启用拟人输入 ✓ 之后请勿在 Windows 设置里删除/停用「微客输入法」" : "此前已启用 ✓";
      await loadImeStatus();
      if (imeStatus?.profile_ok) setTimeout(() => { imeDlg = false; imeNote = ""; }, 1500);
    } catch (e) {
      // 取消 UAC / 提权被拒都不是事故: 明说继续走粘贴, 不吓人不甩锅
      imeNote = "未完成授权, 软件继续用逐字键入正常回复。随时可以再点「启用」重试。";
    } finally { imeBusy = false; }
  }
  // 12-06 老板令: 一键恢复输入法 — 列表里看不到「微客输入法」/ 通道异常时自助重跑注册。
  // 同「启用」链路 (10 分钟提权限流同样生效), 已就位时也把 COM/列表条目免费补一遍。
  let imeRepairNote = $state("");
  let imeRepairOk = $state(false);
  async function repairIme() {
    imeBusy = true; imeRepairNote = ""; imeRepairOk = false;
    try {
      const r = await invoke("ime_repair");
      imeRepairOk = true;
      imeRepairNote = r === "enabled"
        ? "已修复 ✓ 微客输入法已重新登记进系统 (若列表仍未显示, 注销或重启一次即出现)"
        : "通道本就正常, 已顺带把输入法组件重新补登记了一遍 ✓";
      await loadImeStatus();
    } catch (e) {
      imeRepairOk = false;
      imeRepairNote = "未完成授权或系统暂时不允许, 已改用逐字键入方式继续工作, 不影响回复; 稍后可再点一次「一键恢复」。";
    } finally { imeBusy = false; }
  }
  async function openVoiceDlg() {
    if (!requirePro("声音复刻")) return;
    voiceNote = "";
    voiceQuality = null;
    voiceStage = "intro";
    voiceSt = null;
    voiceDlg = true;
    try {
      voiceMics = await invoke("voice_list_mics");
      const def = voiceMics.find(m => m.is_default) || voiceMics[0];
      voiceMic = def ? def.name : "";
      if (!voiceMics.length) voiceNote = "没有检测到麦克风，请检查设备后点「重新检测」。";
    } catch (e) { voiceNote = "读取麦克风失败: " + errText(e); }
  }
  async function rescanMics() {
    try {
      voiceMics = await invoke("voice_list_mics");
      const def = voiceMics.find(m => m.is_default) || voiceMics[0];
      if (def) voiceMic = def.name;
      voiceNote = voiceMics.length ? "" : "没有检测到麦克风，请检查设备。";
    } catch (e) { voiceNote = "读取麦克风失败: " + errText(e); }
  }
  async function startVoiceRec() {
    voiceNote = "";
    voiceQuality = null;
    try {
      await invoke("voice_record_start", { device: voiceMic || null });
      voiceStage = "recording";
      // 80ms 轮询: 音量条要跟得上说话, 又不至于把 UI 拖垮
      voicePollTimer = setInterval(async () => {
        try {
          const s = await invoke("voice_record_status");
          voiceSt = s;
          if (s && s.active && s.secs >= s.max_secs) stopVoiceRec(); // 触到硬上限自动停
        } catch {}
      }, 80);
    } catch (e) {
      voiceNote = errText(e);
      voiceStage = "intro";
    }
  }
  async function stopVoiceRec() {
    if (voicePollTimer) { clearInterval(voicePollTimer); voicePollTimer = null; }
    voiceBusy = true;
    try {
      const r = await invoke("voice_record_stop");
      voiceQuality = r.quality;
      voiceStage = "result";
      await loadVoiceMaterial();
    } catch (e) {
      voiceNote = errText(e);
      voiceStage = "intro";
    } finally {
      voiceBusy = false;
      voiceSt = null;
    }
  }
  async function cancelVoiceRec() {
    if (voicePollTimer) { clearInterval(voicePollTimer); voicePollTimer = null; }
    try { await invoke("voice_record_cancel"); } catch {}
    voiceSt = null;
    voiceStage = "intro";
  }
  function closeVoiceDlg() {
    if (voiceStage === "recording") cancelVoiceRec();
    if (voicePollTimer) { clearInterval(voicePollTimer); voicePollTimer = null; }
    stopVoiceQrPoll();
    voiceDlg = false;
    voiceSt = null;
  }
  // 兜底: 客户已有录音文件
  async function importVoiceFile() {
    try {
      const sel = await open({ multiple: false, filters: [{ name: "录音文件", extensions: ["wav"] }] });
      if (!sel) return;
      voiceBusy = true;
      voiceNote = "";
      const r = await invoke("voice_import_file", { path: Array.isArray(sel) ? sel[0] : sel });
      voiceQuality = r.quality;
      voiceStage = "result";
      await loadVoiceMaterial();
    } catch (e) {
      voiceNote = errText(e);
    } finally {
      voiceBusy = false;
    }
  }
  // 素材 → 云端复刻登记 (拿到专属 voice_id)
  async function enrollVoice() {
    voiceBusy = true;
    voiceNote = "";
    try {
      const r = await invoke("voice_enroll");
      voiceNote = "";
      await loadVoiceMaterial();
    } catch (e) {
      voiceNote = errText(e);
    } finally {
      voiceBusy = false;
    }
  }
  // 音色选择 / 语音开关
  async function setVoiceMode(on) {
    voiceNote = "";
    // v5.9.1 (老板 9/17 要求): 开启前必须先告知"1 条语音扣 3 条额度", 用户确认才开
    if (on && !voiceProfile?.enabled) { voiceEnableConfirm = true; return; }
    try {
      voiceProfile = await invoke("voice_profile_set", { enabled: on, voice: null, voiceName: null, replyMode: null });
    } catch (e) { voiceNote = errText(e); }
  }
  async function confirmVoiceEnable() {
    voiceEnableConfirm = false;
    try {
      voiceProfile = await invoke("voice_profile_set", { enabled: true, voice: null, voiceName: null, replyMode: null });
      voiceNote = "已开启语音回复。";
    } catch (e) { voiceNote = errText(e); }
  }
  // v5.9.1 (老板 9/17 拍板): 语音回复时机 — 客户发语音时 / 所有回复
  // v5.9.3 防呆 (老板 9/17 实测报"选了所有回复却没生效"): invoke 返回的是内存值,
  //   必须再从盘读回核验 (voice_profile_get) 才算真保存 — 读回不符立即人话提示, 不静默。
  async function setVoiceReplyMode(m) {
    voiceNote = "";
    try {
      await invoke("voice_profile_set", { enabled: null, voice: null, voiceName: null, replyMode: m });
      const back = await invoke("voice_profile_get");
      voiceProfile = back;
      if ((back?.reply_mode || "voice_for_voice") !== m) {
        voiceNote = "语音回复时机没能保存成功, 请再点一次; 若反复失败, 请用「问题反馈」把日志发我们。";
      }
    } catch (e) { voiceNote = errText(e); }
  }
  // v5.9.2: label 由按钮传入 (音色 id 已是 qwen-audio-3.0-tts-plus-xxx 长串,
  //   不能再当展示名存进 profile —— 否则界面会把一长串模型名回显给客户)
  async function pickVoice(v, label) {
    voiceNote = "";
    try {
      const name = v === "mine" ? "我的声音" : (label || v);
      const voice = v === "mine" ? (voiceProfile?.cloned_voice_id || "") : v;
      if (!voice) { voiceNote = "还没有复刻音色，请先录制并上传。"; return; }
      voiceProfile = await invoke("voice_profile_set", { enabled: null, voice, voiceName: name });
    } catch (e) { voiceNote = errText(e); }
  }
  // 试听当前音色 (合成一句 → 默认扬声器播, 不切任何设备)
  async function previewVoice() {
    voiceBusy = true; voiceNote = "";
    try {
      await invoke("voice_say", { text: "您好，欢迎光临，请问有什么可以帮您？" });
      await invoke("voice_preview_play");
    } catch (e) { voiceNote = errText(e); }
    finally { voiceBusy = false; }
  }
  // 测试一条 (只发文件传输助手, 后端有 OCR 会话闸)
  async function testVoiceSend() {
    voiceBusy = true; voiceNote = "";
    try {
      const r = await invoke("voice_test_send", { text: "您好，欢迎光临，请问有什么可以帮您？我们这款商品现在有现货。" });
      voiceNote = `已发到文件传输助手（${r.secs} 秒语音），请在微信里点开听效果。`;
    } catch (e) { voiceNote = errText(e); }
    finally { voiceBusy = false; }
  }
  /// 录制窗里的实时判定 → 颜色 (与后端语音卡同源, 不搞第二套标准)
  function voiceLevelColor(v) {
    if (v === "good") return "var(--wx-green)";
    if (v === "too_low" || v === "high") return "#d64545";
    if (v === "low") return "#c88a00";
    return "var(--text-3)";
  }

  // ── v5.7.0 (老板 9/7 拍板): 软件更新状态 ──
  //   state: idle | checking | downloading | done
  //   cachedInfo: 启动自检缓存的 VersionInfo (前端只展示, 不阻塞 UI)
  let updater = $state({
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
  let dlWatchStartAt = 0; // v5.9.5: 更新流程整体超时兜底 (15 分钟无结果 → 停轮询+人话提示)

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
    dlWatchStartAt = Date.now();
    dlTimer = setInterval(async () => {
      try {
        const p = await invoke("updater_progress");
        if (p) onUpdaterProgress(p);
      } catch (_) { /* 命令失败不影响下载本身 */ }
      const ph = dlProgress?.phase;
      if (ph === "downloading" && Date.now() - dlLastMoveAt > 60000) dlStalled = true;
      // v5.9.5 (老板 9/17 · 朋友反馈"一直停在正在校验"防呆): 更新流程整体超时兜底。
      //   客户机曾因"安装文件被占用"卡在隐藏对话框上 (根因已修), 但任何未来的未知卡点
      //   都不该让界面永远转圈 —— 15 分钟无结果 → 停止轮询 + 人话提示 + 给手动下载。
      if (Date.now() - dlWatchStartAt > 15 * 60 * 1000) {
        stopDlWatch();
        updater.state = "idle";
        updater.error = "更新过程超时未完成。若软件仍可用，请点「手动下载」到浏览器下载，关闭本软件后双击安装；或重启电脑后重试更新。";
        return;
      }
      // 下载/校验/安装阶段结束就停轮询 (失败时 updater.state 已回到 idle)
      if (updater.state !== "downloading" && ph !== "downloading" && ph !== "verifying" && ph !== "installing") stopDlWatch();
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
  }
  // appVersion 复用 L153 的 $state (initStatus 里 getVersion() 填真实版本)

  async function checkForUpdate() {
    updater.state = "checking";
    updater.error = "";
    try {
      const info = await invoke("updater_check_default");
      updater.cachedInfo = info;
      updater.lastCheckAt = new Date().toLocaleString("zh-CN", { hour12: false });
      if (!isRemoteNewer(info.version, appVersion)) {
        // 云端版本不比本地新 (同版或更旧) → 不当更新展示; 落后时顺手清掉启动缓存防误装
        if (updater.cachedInfo && !isRemoteNewer(updater.cachedInfo.version, appVersion)) {
          try { await invoke("updater_clear_cached_update"); } catch {}
          updater.cachedInfo = null;
        }
        updater.state = "done";
      } else {
        updater.state = "idle"; // 有真新版 → 显示「立即更新」按钮
      }
    } catch (e) {
      updater.error = "检查失败: " + errText(e); // 终审 9/22: 后端原始串 (HTTP GET: ...) 不见客户
      updater.state = "idle";
    }
  }

  async function startUpdate() {
    if (!updater.cachedInfo) return;
    if (!confirm(`确认升级到 v${updater.cachedInfo.version}?\n\n下载安装包后会自动重启应用。`)) return;
    updater.state = "downloading";
    updater.error = "";
    // v5.8.16: 下载全程显示进度 (事件 + 1s 轮询兜底)
    startDlWatch();
    try {
      // 9/21: guarded 版 = 后端再做一次"目标版本必须比本地新"方向核验 (防降级安装的最后一道闸)
      await invoke("updater_download_and_install_guarded", { versionInfo: updater.cachedInfo });
      // NSIS 装完会拉起新进程 (带 --update), 当前进程即将被覆盖
      // 给用户一个 Toast 提示即将重启
      settingNote = `正在升级到 v${updater.cachedInfo.version}…\n升级完成后会自动重启。`;
    } catch (e) {
      // 后端已把"下载/校验失败"翻译成人话 (含已下载量/建议), 直接展示
      updater.error = errText(e);
      updater.state = "idle";
    } finally {
      stopDlWatch();
    }
  }

  async function dismissUpdate() {
    try {
      await invoke("updater_clear_cached_update");
      updater.cachedInfo = null;
    } catch (e) {
      updater.error = "清除失败: " + errText(e);
    }
  }

  // 启动时: 读启动自检缓存。终审 9/22 修竞态: appVersion 初始是空串, 等 initStatus 异步回填;
  //   旧写法在 onMount 赢了竞态时 isRemoteNewer(新版, "") 恒 false → 把后端启动自检刚写入的
  //   真新版缓存清掉, 更新触达被自己削弱成只剩手动检查。现在先自己取版本, 取不到就不动缓存。
  onMount(async () => {
    loadFeed().catch(() => {});
    try {
      if (!appVersion) {
        try { appVersion = await getVersion(); } catch { /* initStatus 会再填 */ }
      }
      const cached = await invoke("updater_get_cached_update");
      if (cached && cached.version) {
        if (appVersion && isRemoteNewer(cached.version, appVersion)) {
          updater.cachedInfo = cached;
        } else if (appVersion) {
          // 只有确认了本地版本且缓存确实是旧版才清; 版本未知时宁可不动 (不清缓存不展示)
          try { await invoke("updater_clear_cached_update"); } catch {}
        }
      }
    } catch {}
    // 终审 9/22: 客户端长期挂着也要能收到新版 — 每 4 小时静默查一次 (方向闸在前端 isRemoteNewer, 静默失败不打扰)
    const periodicCheck = async () => {
      try {
        const info = await invoke("updater_check_default");
        if (info && info.version && appVersion && isRemoteNewer(info.version, appVersion)) {
          updater.cachedInfo = info;
        }
      } catch (e) { console.error("[update] 定时检查失败", e); }
    };
    setInterval(periodicCheck, 4 * 60 * 60 * 1000);
  });

  // ── X 关闭弹窗 (老板 8/25 12:33+ 拍板: 最小化/退出 + 记住选择) ──
  let closeDialog = $state(false);
  let closeRemember = $state(false);

  // ── v5.3 统计驾驶舱 (老板 17:45+ 拍板) ──
  let stats = $state({
    today: { fires: 0, replies: 0, hit_rate: 0, avg_latency_ms: 0,
             dedup_skips: 0, kb_hits: 0, dead_loops: 0,
             blacklist_skips: 0, group_skips: 0, date: "" },
    history: [],
  });
  let statsLoaded = $state(false);

  // ── 启动副作用登记 (v5.8.8, 9/13 审计 P2) ──
  //   原来的事件监听与三个 setInterval 都没有注销点 (grep unlisten = 0 命中):
  //   webview 一旦重挂载, 监听器与轮询就会叠加 (重复 refresh / 重复 toast)。
  //   这里把 unlisten 与 clearInterval 统一收进数组, 由启动 $effect 的清理函数一次性执行。
  const startCleanups = [];
  let bootStarted = false;
  let bootLoadFail = $state(false); // 终审 9/22: 启动加载任一失败 → 顶部一行可点重试
  function retryBootLoads() {
    bootLoadFail = false;
    loadPersonas().catch(() => { bootLoadFail = true; });
    loadKb().catch(() => { bootLoadFail = true; });
    loadKbPacks().catch(() => { bootLoadFail = true; });
    loadSuggestions().catch(() => { bootLoadFail = true; });
    refreshMedia().catch(() => { bootLoadFail = true; });
    loadWhitelist().catch(() => { bootLoadFail = true; });
    loadBlacklist().catch(() => { bootLoadFail = true; });
  }

  /// 登记式监听: 捕获 unlisten 供统一注销。
  ///   同时把每个 listen 各自 try/catch —— 原实现是 5 个 await 顺序注册, 任何一个
  ///   抛错都会让**后面几个永远不注册** (正是"前端没监听状态事件 = 假连接"那类事故的重演), 
  ///   且 rejection 无人处理。现在单个失败只影响它自己。
  async function listenTracked(event, handler) {
    try {
      const un = await listen(event, handler);
      startCleanups.push(un);
    } catch (e) {
      console.error("[listen] 事件注册失败:", event, e);
    }
  }

  // 状态事件监听 (后端 emit "bot-status")
  async function initStatus() {
    // 2026-12-04 老板令: 启动回填待人工名单 (manual_pending.json 重启不丢) + 语音偏好
    loadVoicePref();
    refreshManualPending();
    refreshReplyMode();
    // 3 分钟超时自动接回发生在后端停答闸 (懒清除), 前端 30s 轮询同步名单
    setInterval(() => { refreshManualPending(); }, 30000);
    // v5.8.16: 下载进度事件 (老板 9/14 客户反馈"一直下载中" —— 让进度实时可见)
    await listenTracked("updater-progress", (e) => onUpdaterProgress(e.payload));
    // 12-07 假死修复: CSV 蒸馏块级进度 (蒸馏挪到后端阻塞线程后, 窗口不再"未响应",
    //   弹窗实时显示"已处理 X/Y 块", 同 updater-progress 先例)
    await listenTracked("qa-distill-progress", (e) => { csvProgress = e.payload || null; });
    // v5.6.0 (9/6 老板拍板): 关于页用真实版本号 (不再硬编码 v5.4.0)
    try { appVersion = await getVersion(); } catch (_) { /* keep fallback */ }
    // A42: 真人老板介入通道 — Toast 之外, 首页红标 + 待人工名单 (点开软件一眼看到谁在等)
    //   2026-12-04 老板令: ai_mark ([NEED_BOSS] 标记/安抚句) = 进入待人工 →
    //   刷新名单 + 语音播报 (个微/企微各一句) + 软件内小弹窗;
    //   license/dead_loop 等告警仍只进流水, 不进待人工名单。
    //   P2-14 (12-04 盘查修复): self_chat 熔断同样真进了待人工 (add_with_hold 30 分钟)
    //   却只有流水没语音没弹窗 = 老板不知道 AI 停了。与 ai_mark 同待遇。
    await listenTracked("boss-needed", (e) => {
      const ev = e.payload || {};
      if ((ev.source === "ai_mark" || ev.source === "self_chat") && ev.chat) {
        speakManual(ev.line || "");
        showManualToast({ line: ev.line || "", name: ev.chat, preview: ev.preview || "" });
        refreshManualPending();
      }
      flow = [
        { _id: ++flowSeq, time: new Date().toLocaleTimeString("zh-CN", { hour12: false }),
          kind: "error", stage: "need_boss", chat: ev.chat || "", text: "需人工: " + (ev.preview || "") },
        ...flow
      ].slice(0, 14);
    });
    await listenTracked("wechat-tray-needed", (e) => {
      // v5.9.10 (老板 9/18 拍板: 取消自动弹出微信窗口, 改为强提醒):
      //   微信被收进托盘时后端不再动窗口, 只推这个事件 → 界面必须"说到脸上":
      //   ① 进待办红条 (最显眼, 可操作指引) ② 弹窗一次 ③ 消息记录留痕。
      // v5.9.16: payload "login"|"tray" 区分登录页/托盘两种状态, 文案各说各话。
      trayReason = (e && e.payload === "login") ? "login" : "tray";
      wechatTrayNeeded = true;
      if (!trayDialogShown) {
        trayDialogShown = true;
        trayDialog = true;
      }
      flow = [
        { _id: ++flowSeq, time: new Date().toLocaleTimeString("zh-CN", { hour12: false }),
          kind: "error", stage: "need_boss",
          text: trayReason === "login"
            ? "微信还没登录: 请在微信窗口点「进入微信」(或手机扫码) 登录, 之后会自动继续回复"
            : "找不到微信窗口: 微信被收进托盘了, 请点开微信窗口 (别点 × 收进托盘), 之后会自动继续回复" },
        ...flow
      ].slice(0, 14);
    });
    // MERGE-20261130 阶段4-4: 企微被收进托盘/卡登录页 → 后端 taskbar_actuator 按线推
    //   wecom-tray-needed (个微事件名逐字不变, 双端并发下两线提醒互不吞)。
    await listenTracked("wecom-tray-needed", (e) => {
      wcTrayReason = (e && e.payload === "login") ? "login" : "tray";
      wcTrayNeeded = true;
      if (!wcTrayDialogShown) {
        wcTrayDialogShown = true;
        wcTrayDialog = true;
      }
      flow = [
        { _id: ++flowSeq, time: new Date().toLocaleTimeString("zh-CN", { hour12: false }),
          kind: "error", stage: "need_boss",
          text: wcTrayReason === "login"
            ? "企业微信还没登录: 请在企业微信窗口扫码登录, 之后会自动继续回复"
            : "找不到企业微信窗口: 企业微信被收进托盘了, 请点开企业微信窗口 (别点 × 收进托盘), 之后会自动继续回复" },
        ...flow
      ].slice(0, 14);
      // 红条 10 秒后收 (与个微 wechatPids 复位同节奏; 弹窗留到用户点「知道了」)
      setTimeout(() => { wcTrayNeeded = false; wcTrayDialogShown = false; }, 10000);
    });
    // v5.9.17: 聊天区持续零读 = 微信渲染疑似挂死 (9/20 下午白屏十几轮实锤, 当时老板毫不知情)
    await listenTracked("wechat-render-stuck", () => {
      wechatRenderStuck = true;
      renderDialog = true;
      flow = [
        { _id: ++flowSeq, time: new Date().toLocaleTimeString("zh-CN", { hour12: false }),
          kind: "error", stage: "need_boss",
          text: "微信聊天区连续几轮读不到内容 (疑似显示卡住): 建议退出微信重新打开, 恢复后本提醒自动消失" },
        ...flow
      ].slice(0, 14);
    });
    await listenTracked("wechat-render-ok", () => {
      wechatRenderStuck = false;
      renderDialog = false;
    });
    await listenTracked("bot-status", (e) => {
      const ev = e.payload;
      statusKind = (ev.kind || "idle").toLowerCase();
      statusText = ev.text || "";
      // 老板 8/28 07:12+ 拍板: 把后端的 chat + stage 一并捕获, 前端模板可渲染阶段标签和联系人
      const evChat = ev.chat || "";
      const evStage = ev.stage || "";
      // v5.9.2 (老板 9/17 拍板): 「微信窗口太小」必须**强提醒弹窗**, 不能只写一行状态文字。
      //   老板原话: "小于800*600不工作合理，但是，需要强提醒，比如弹出窗口提醒。"
      //   为什么必须弹窗: 窗口小的时候程序**整轮直接中止** (ROI detect 失败 → 任何消息都不回),
      //   而界面上仍显示"等待消息中" —— 看起来活着其实什么都没干 (假活)。老板9/17实测正是
      //   卡在 784x735 上, 语音不转文字/消息不回, 却没有任何提示。后端已按 stage 5 秒节流,
      //   这里再加一道前端闸 (同一症状 10 分钟内只弹一次), 避免反复打断。
      if (evStage === "WindowTooSmall") {
        const now = Date.now();
        winTooSmallActive = true; // 常驻横幅 (下一轮真跑起来才清)
        if (now - winTooSmallShownAt > 600000) {
          winTooSmallShownAt = now;
          winTooSmallMsg = statusText || "微信窗口太小, 请把窗口拉大";
          winTooSmallPopup = true;
        }
      } else if (evStage === "MessageReceived" || evStage === "Replied") {
        // 能收到消息/发出回复 = 这一轮真的跑起来了 (说明窗口已够大) → 撤掉横幅
        winTooSmallActive = false;
      }
      // v5.9.7 (老板 9/17 客户实报"TSF 输入法有问题→一句都没发出去"):
      //   后端在"引擎没启用/通道异常"时发这个阶段 → 主页立刻出现一键启用横幅 (无视 7 天暂不,
      //   因为这时候是"真的出事了", 不是"建议优化")。
      if (evStage === "InputEngineOff") {
        imeBannerOn = true;
        imeBannerMsg = statusText || "";
        loadImeStatus();
      }
      // v5.3 CURRENT FLOW 时间线: 滚动画加新事件 (保留 8 条)
      flow = [
        { _id: ++flowSeq, time: new Date().toLocaleTimeString("zh-CN", { hour12: false }),
          kind: statusKind, stage: evStage, chat: evChat, text: statusText },
        ...flow
      ].slice(0, 14);
      // 11/29 极简版: 每轮收尾 (已回复/跳过) 后静默刷新当天处理记录
      if (evStage === "Replied" || evStage === "Skipped") scheduleFeedRefresh();
    });

    // 后端 X 点击 → 弹窗让用户选 (老板 8/25 12:33+ 拍板)
    await listenTracked("close-requested-ui", () => {
      closeDialog = true;
    });

    // 后端自动启动消息识别成功 → 同步 running 状态 (老板 8/25 13:28+ 拍 A)
    await listenTracked("trigger-auto-started", () => {
      running = true;
      statusKind = "idle";
      statusText = "正在等待消息...";
      // v5.3 FLOW 加一条
      flow = [
        { _id: ++flowSeq, time: new Date().toLocaleTimeString("zh-CN", { hour12: false }),
          kind: "success", text: "消息识别已启动" },
        ...flow
      ].slice(0, 14);
    });

    // v5.34.1 (老板 9/1 11:46+ 拍 A): 后端 KB init 完成后 emit "kb_ready"
    //   旧版: 前端 onMount loadKb() 早于后端 init → 拿到空 list → UI 永远显示 0
    //   修: 后端 init 完 emit → 前端 listen 自动 refreshKb() → UI 立刻显示 38+25
    await listenTracked("kb_ready", () => {
      console.log("[v5.34.1] kb_ready 事件 → 自动 refreshKb()");
      // v5.9.6: 加 catch —— 事件回调里裸调用 async 函数失败会变成未捕获的 Promise rejection
      //   (UI 静默不更新, 只有控制台报错), 至少留下可排查的记录
      refreshKb().catch((e) => console.warn("[kb_ready] refreshKb 失败:", e));
      // A40: KB 加载完触发后, 也刷新 embedding 索引数显示
      loadEmbedCount();
    });
    // v5.9.37: 词库批量同步进度 (后端 backfill 每批 emit)。total=0 直接不显示。
    await listenTracked("kb_backfill_progress", (e) => {
      const p = e?.payload || {};
      if (!p.total) { kbSync = null; return; }
      kbSync = { done: p.done ?? 0, total: p.total, finished: !!p.finished };
      if (p.finished) {
        kbSyncJustDone = true;
        loadEmbedCount();
        setTimeout(() => { kbSyncJustDone = false; kbSync = null; }, 4000);
      }
    });
    // 9/20 手动挡: 画像草稿回填 (后端线程生成完 emit)。只认当前弹窗的 chat_id,
    //   成功 → 草稿填编辑框等老板保存; 失败 → 人话提示 (根除旧"已触发却永远不来"的假成功)。
    await listenTracked("profile-draft", (e) => {
      const p = e.payload || {};
      profileGenerating = false;
      if (p.chat_id !== profileEditing) return;
      if (p.ok) {
        profileAiInput = p.draft || "";
        profileNote = "草稿已生成, 请检查修改后点「保存 AI 画像」";
      } else {
        profileNote = "生成失败: " + (p.error || "未知原因");
      }
    });

    // 11/29 (老板令): 一键汇总结论 (后端线程归纳完 emit)。只回建议文本, 不自动写知识库。
    await listenTracked("feed-summary", (e) => {
      const p = e.payload || {};
      feedSummaryBusy = false;
      if (p.ok) {
        feedSummary = p.text || "";
        feedNote = `已归纳 ${p.count || 0} 条待确认回答 — 逐条改完点「保存并存入知识库」`;
      } else {
        feedNote = "汇总失败: " + (p.error || "未知原因");
      }
    });

    // v5.9.0 (老板 9/16): 声音素材回显 — 设置页语音卡要显示"已录制 N 秒"
    loadVoiceMaterial().catch(() => {});
  }

  // v5.3 加载统计
  async function refreshStats() {
    try {
      const r = await invoke("stats_get");
      stats = r;
      statsLoaded = true;
    } catch (e) { console.error("[stats] refresh fail:", e); }
  }

  // ── 批 A v4: 登录/注册/购买套餐 (老板 8/25 拍板, 走 wechatbot-auth 4460 + wechatbot-payment 4470) ──
  let authed = $state(false);               // 是否已登录
  let authPhone = $state("");               // 当前手机号
  let account = $state(null);               // {active, plan, expires_at, days_left, ...}
  let authView = $state("login");           // login / register / forgot
  let authPhoneInput = $state("");
  let authPwdInput = $state("");
  let authPwdInput2 = $state("");           // 老板 8/27 P3 拍板: 确认密码 (重置密码视图)
  let authSmsCode = $state("");
  // 注册推荐码 (选填, 云端绑定后朋友注册成功双方各得 500 条, 有效期 1 个月)
  let authReferralCode = $state("");
  let authBusy = $state(false);
  // 推荐有礼 + 激活码: 账号页两卡片
  let refData = $state(null);               // referral_summary 的 data: ref_code/ref_link (推荐码与复制链接)
  let refNote = $state("");
  let bindCodeInput = $state("");
  let bindBusy = $state(false);
  let bindDone = $state(false);             // 补绑成功后收起输入行
  let redeemInput = $state("");
  let redeemBusy = $state(false);
  let redeemNote = $state("");
  let redeemOkMsg = $state("");
  let authErr = $state("");
  // A23(老板 9/3 拍板): 注册协议勾选 + 协议文档弹窗
  let agreeTerms = $state(false);
  let legalDlg = $state(null);   // null | "user" | "privacy"
  // A24: 设置页问题反馈
  let reportNote = $state("");
  let reportDir = $state("");

  let reportBusy = $state(false); // v5.9.16: report_pack 已 async 化(不再占主线程串行), 双击会并发收集 → 前端加锁
  async function collectReport() {
    if (reportBusy) return;
    reportBusy = true;
    reportNote = "正在收集...";
    try {
      const r = await invoke("report_pack");
      reportDir = r.dir;
      reportNote = `已收集 ${r.files} 个文件, 保存在: ${r.dir}`;
      try { await invoke("open_report_dir", { dir: r.dir }); } catch (e) { console.log("[report] 打开目录失败:", e); }
    } catch (e) {
      reportNote = "收集失败: " + errText(e);
    } finally {
      reportBusy = false;
    }
  }

  async function openMail() {
    try {
      await invoke("open_feedback_mailto");
    } catch (e) {
      reportNote = "打开邮件客户端失败: " + errText(e) + " (可手动发邮件到 22109906@qq.com 并附上日志文件夹)";
    }
  }
  let authNote = $state("");
  let smsCooldown = $state(0);             // 倒计时秒
  let rememberLogin = $state(true);        // 老板 8/26 拍板: 记住账号密码 30天 (默认勾选)
  let rememberDaysLeft = $state(0);        // 距到期天数 (仅显示用)
  let licenseActive = $state(false);        // 老板 8/26 12:59 拍板: 套餐激活状态 (false=AI走兜底)
  // v5.6.0 (老板 9/6 拍板): 到期前提醒 — 已激活且剩余 ≤3 天时, 顶栏账号按钮转琥珀色 + 倒计时。
  //   遵 8/28 16:25 拍板"主页不放横幅": 提醒只走账号按钮, 点按钮进账号页 (页内常驻购买/续费入口)
  const trialSoon = $derived(
    licenseActive && account && typeof account.days_left === "number" && account.days_left >= 0 && account.days_left <= 3
  );
  const trialSoonText = $derived(trialSoon ? (account.days_left === 0 ? "今日到期" : `${account.days_left} 天后到期`) : "");
  // 老板 8/28 12:00+ 拍板: 启动 10 分钟内不查授权/不显示横幅 (避免云端 verify 启动期失败误报)
  const APP_STARTED_AT = Date.now();
  const LICENSE_GRACE_MS = 10 * 60 * 1000;  // 10 分钟静默期
  function inLicenseGrace() {
    return Date.now() - APP_STARTED_AT < LICENSE_GRACE_MS;
  }

  // 套餐
  let plans = $state([]);
  let selectedPlan = $state("pro_yearly");
  // M3 (老板 9/9 完善升级逻辑): 升级/续费报价 — 服务端算抵扣/顺延, 客户端只展示 + 按报价下单
  let planQuote = $state(null);              // {action, pay, credit, extendDays, message}
  const buyLabel = $derived.by(() => {
    const q = planQuote;
    if (q && q.action !== "new" && q.action !== "reject" && q.pay != null) {
      const name = q.action === "renew" ? "立即续费" : q.action === "buyup" ? "补差升级" : "抵扣换购";
      return `${name} ¥${q.pay}`;
    }
    if (q && q.action === "reject") return "暂不可购 (看下方说明)";
    return `立即购买 ${plans.find((p) => p.id === selectedPlan)?.label || ""}`;
  });
  async function refreshQuote() {
    if (!authed) { planQuote = null; return; }
    try {
      const r = await invoke("pay_get_quote", { plan: selectedPlan });
      planQuote = r?.data?.quote ?? null;
    } catch (_) {
      planQuote = null;  // 报价失败 = 静默回退普通购买流程, 不拦老板
    }
  }
  // 进套餐页: 套餐没拉到(启动时瞬态失败会永远卡"加载中") → 自动补拉; 同时刷新报价
  // 本次进入套餐页是否已对过账 (普通 let, 不进响应式依赖, 防止 $effect 自激)
  let packReconciledForPage = false;
  $effect(() => {
    if (page === "plans") {
      if (plans.length === 0) loadPlans();
      if (authed && selectedPlan) refreshQuote();
      if (authed && !packReconciledForPage) {
        packReconciledForPage = true;
        reconcilePacks();
      }
    } else {
      packReconciledForPage = false;
    }
  });
  let orderResult = $state(null);           // {trade_no, url_qrcode, url}
  let showQrDialog = $state(false);
  let payBusy = $state(false);
  let payPackQty = $state(1);               // 12-01 定价终令: 本笔加油包订单数量 (订阅单=1, 仅 pack* 有意义)
  let packQtySel = $state(1);               // 12-01 定价终令: 套餐页加油包数量选择器当前值 (1-99)
  // 老板 8/26 20:19+ 拍板: 让老板看见订单真实 status, webhook 失效时也能自救
  let payOrderStatus = $state("UNKNOWN");   // UNKNOWN/PENDING/PAID/ACTIVATED
  let payLastCheck = $state(0);             // 上次成功 query 时间戳
  let payForcing = $state(false);           // "我已付款" 按钮触发中
  // 老板 9/6 报「付款二维码不显示」: 弹窗开久了虎皮椒 QR 签名过期 → 裂图无恢复。
  // qrStale = 二维码已失效 (img onerror 或订单龄>2h), 显示重新生成; qrTimer 收口防轮询叠加
  let qrStale = $state(false);
  let qrTimer = null;
  const QR_MAX_AGE_MS = 2 * 60 * 60 * 1000; // 虎皮椒 QR 常见有效期 2h, 到点主动判过期

  // 套餐 id → 人话。服务端返回的是 std_monthly / pro_yearly / unl_quarterly 这类 id,
  //   旧码只认裸 monthly/quarterly/yearly → 所有真实付费客户在账号页都显示"未购买"。
  function planDisplayName(raw) {
    const s = String(raw || "").toLowerCase();
    if (!s) return "未购买";
    if (s.includes("free")) return "免费版";
    if (s.includes("trial")) return "试用版";
    const tier = s.includes("unl") ? "畅享版" : s.includes("pro") ? "专业版" : s.includes("std") ? "标准版" : "";
    const period = s.includes("yearly") ? "年卡" : s.includes("quarterly") ? "季卡" : s.includes("monthly") ? "月卡" : "";
    if (tier && period) return tier + " · " + period;
    if (tier) return tier;
    return raw;
  }

  // v5.9.9: 有效期/剩余时长中文化 (客户可见文案红线: 界面不许露 ISO 串/英文)
  function fmtExpiry(iso) {
    const s = String(iso || "").trim();
    if (!s) return "—";
    const d = new Date(s);
    if (isNaN(d.getTime())) return s;
    if (d.getFullYear() >= 2100) return "长期有效";
    return `${d.getFullYear()}年${d.getMonth() + 1}月${d.getDate()}日`;
  }
  function fmtDaysLeft(days) {
    const n = Number(days);
    if (!isFinite(n)) return "—";
    return n > 3650 ? "长期有效" : `${n} 天`;
  }

  async function refreshAccount() {
    try {
      const r = await invoke("auth_account");
      // r 是 wechatbot-auth /api/auth/verify 返回 {code, message, data:{user_id, account}}
      const acct = r?.data?.account ?? r?.account ?? r;
      account = acct;
      // 老板 8/26 12:59 拍板: 登录成功即进 UI, 不看 active
      // active 只影响 AI 回复 (未激活走兜底), 不拦截登录
      authed = true;
      // 输入框为空时不回写 (激活码兑换等场景也会刷新账号, 不能把已显示的手机号冲掉)
      if (authPhoneInput) authPhone = authPhoneInput;
      licenseActive = !!acct?.active;
    } catch (e) {
      // 只有"确实未登录 / 令牌失效"才踢回登录页。
      //   旧码任何异常(网络抖动、云端 5xx)都 authed=false → 支付弹窗每 5s 轮询,
      //   一次网络抖动就把正在付款的客户踢回登录页。
      const es = String(e);
      if (/未登录|登录已过期|令牌|unauthorized|401/i.test(es)) {
        authed = false;
      } else {
        authNote = "网络异常, 状态刷新失败, 稍后自动重试";
      }
    }
  }

  // 老板 8/26 12:59 拍板: 套餐激活状态 (未激活 → AI 走兜底, UI 显示横幅)
// 老板 8/28 12:00+ 拍板: 启动 10 分钟静默期内不调云端 verify (避免启动期网络抖动污染缓存)
  // ==================== 推荐有礼 + 激活码 ====================
  async function loadReferral() {
    try {
      const r = await invoke("referral_summary");
      refData = r?.data ?? r;
      refNote = "";
    } catch (e) {
      refNote = errText(e);
    }
  }

  async function copyRefLink() {
    const link = refData?.ref_link || refData?.ref_code || "";
    if (!link) return;
    try {
      await navigator.clipboard.writeText(link);
      refNote = "推荐链接已复制, 可以发给朋友了";
    } catch {
      refNote = "复制失败, 请手动长按复制: " + link;
    }
  }

  async function bindReferral() {
    if (bindBusy) return;
    bindBusy = true; refNote = "";
    try {
      await invoke("referral_bind", { code: bindCodeInput });
      bindDone = true;
      refNote = "绑定成功";
      bindCodeInput = "";
    } catch (e) {
      refNote = errText(e);
    } finally {
      bindBusy = false;
    }
  }

  async function redeemActivation() {
    if (redeemBusy) return;
    redeemBusy = true; redeemNote = ""; redeemOkMsg = "";
    try {
      const r = await invoke("pay_redeem_code", { code: redeemInput });
      const expires = r?.data?.expires_at ?? "";
      redeemOkMsg = expires ? `兑换成功! 套餐已开通到 ${fmtExpiry(expires)}` : "兑换成功!";
      redeemNote = "";
      redeemInput = "";
      await refreshAccount();
      await refreshLicense();
    } catch (e) {
      redeemNote = errText(e);
    } finally {
      redeemBusy = false;
    }
  }

  // 老板 8/26 12:59 拍板: 套餐激活状态 (未激活 → AI 走兜底, UI 显示横幅)
// 老板 8/28 12:00+ 拍板: 启动 10 分钟静默期内不调云端 verify (避免启动期网络抖动污染缓存)
  async function refreshLicense() {
    if (inLicenseGrace()) {
      // 静默期: 不查云端, 强制显示已激活 (横幅不显示, AI 回复正常走云端)
      licenseActive = true;
      return;
    }
    try {
      const r = await invoke("license_status");
      licenseActive = !!r?.active;
    } catch (e) {
      console.error("[license] refresh fail:", e);
    }
  }

  async function sendSmsCode(purpose) {
    if (!/^1[3-9]\d{9}$/.test(authPhoneInput)) {
      authErr = "请输入正确的手机号";
      return;
    }
    authBusy = true; authErr = "";
    try {
      await invoke("auth_send_sms", { phone: authPhoneInput, purpose });
      authNote = "验证码已发送, 请查收短信";
      smsCooldown = 60;
      const timer = setInterval(() => {
        smsCooldown -= 1;
        if (smsCooldown <= 0) clearInterval(timer);
      }, 1000);
    } catch (e) {
      authErr = "发送失败: " + errText(e);
    } finally {
      authBusy = false;
    }
  }

  async function doRegister() {
    if (!authPhoneInput || !authSmsCode || !authPwdInput) {
      authErr = "请填写手机号/验证码/密码";
      return;
    }
    if (authPwdInput.length < 6 || !/[a-zA-Z]/.test(authPwdInput) || !/[0-9]/.test(authPwdInput)) {
      authErr = "密码至少 6 位, 包含字母和数字";
      return;
    }
    authBusy = true; authErr = "";
    try {
      const r = await invoke("auth_register", {
        phone: authPhoneInput,
        smsCode: authSmsCode,
        password: authPwdInput,
        referralCode: authReferralCode.trim() || null,
      });
      authNote = "注册成功! 自动登录中...";
      // v5.3.1 老板 8/26 拍板: 记住账号密码 30天
      await invoke("auth_save_credentials", { phone: authPhoneInput, password: rememberLogin ? authPwdInput : null });
      await refreshAccount();
    } catch (e) {
      authErr = "注册失败: " + errText(e);
    } finally {
      authBusy = false;
    }
  }

  async function doLogin() {
    if (!authPhoneInput || !authPwdInput) {
      authErr = "请填写手机号和密码";
      return;
    }
    authBusy = true; authErr = "";
    try {
      await invoke("auth_login", { phone: authPhoneInput, password: authPwdInput });
      // v5.9 老板 8/31 12:26 反馈修复: 登录成功立即进 UI, 不等 auth_account
      //   原因: config.json 缺 ai 字段时 account_info() 抛 "auth config missing",
      //         refreshAccount() catch 会把 authed 盖回 false, 表现就是"登录成功但没跳转"
      authed = true;
      authPhone = authPhoneInput;
      authNote = "登录成功!";
      // A45: 登录成功 → 恢复主窗尺寸 (登录时窗口收成了 420x720 小窗)
      invoke("set_login_mode", { login: false }).catch(e => console.error("[set_login_mode]", e));
      // 后台异步刷套餐状态 (失败不影响主流程)
      refreshAccount().catch(e => console.error("[post-login refreshAccount]", e));
      // 登录后对账一次加油包: 服务端回调只标单, 入账方只有客户端
      reconcilePacks();
      // v5.3.1 老板 8/26 拍板: 记住账号密码 30天 (后台, 不阻塞跳转)
      invoke("auth_save_credentials", { phone: authPhoneInput, password: rememberLogin ? authPwdInput : null })
        .catch(e => console.error("[post-login save_credentials]", e));
    } catch (e) {
      authErr = "登录失败: " + errText(e);
    } finally {
      authBusy = false;
    }
  }

  async function doLogout() {
    authBusy = true;
    try {
      await invoke("auth_logout_full");  // v4: 同时清 phone + jwt + config
      authed = false;
      account = null;
      authPhone = "";
      // 清掉支付弹窗残留 (订单态与到账基线属于上一个账号, 带到下一个账号会误判到账)
      orderResult = null;
      payOrderedPlanId = "";
      payBaselinePlan = "";
      payBaselineExpires = "";
      payBaselineActive = false;
      payOrderStatus = "UNKNOWN";
      closeQrDialog();
      authPhoneInput = "";
      authPwdInput = "";
      authSmsCode = "";
      authNote = "已退出登录";
      // A45: 退出登录 → 收回登录小窗
      invoke("set_login_mode", { login: true }).catch(e => console.error("[set_login_mode]", e));
    } finally {
      authBusy = false;
    }
  }

  // 重置密码 (手机号 + 验证码 + 两次新密码)
  async function doResetPassword() {
    if (!authPhoneInput || !authSmsCode || !authPwdInput || !authPwdInput2) {
      authErr = "请填写手机号/验证码/新密码/确认密码";
      return;
    }
    if (authPwdInput !== authPwdInput2) {
      authErr = "两次输入的密码不一致";
      return;
    }
    if (authPwdInput.length < 6 || !/[a-zA-Z]/.test(authPwdInput) || !/[0-9]/.test(authPwdInput)) {
      authErr = "密码至少 6 位, 包含字母和数字";
      return;
    }
    authBusy = true; authErr = "";
    try {
      await invoke("auth_reset_password", {
        phone: authPhoneInput,
        smsCode: authSmsCode,
        newPassword: authPwdInput
      });
      authNote = "密码重置成功! 请用新密码登录";
      authView = "login";
      authPwdInput = "";
      authPwdInput2 = "";
      authSmsCode = "";
    } catch (e) {
      authErr = "重置失败: " + errText(e);
    } finally {
      authBusy = false;
    }
  }

  async function loadPlans() {
    try {
      const r = await invoke("pay_get_plans");
      plans = r?.data?.plans ?? r?.plans ?? [];
    } catch (e) {
      console.error("loadPlans fail:", e);
    }
  }

  // 到账基线快照: 在下单那一刻记录 (plan/到期时间/active)。
  //   续费与升级的客户付款前后 active 恒为 true, 所以 active 不能当"已到账"的判据;
  //   唯一可靠的信号是 plan 或到期时间相对下单基线发生了变化。
  let payBaselinePlan = "";
  let payBaselineExpires = "";
  let payBaselineActive = false;
  let payOrderedPlanId = "";

  // 支付弹窗要展示的"本单"套餐 (label + 牌价): 优先用服务端回传的 orderResult.plan,
  //   缺失时才退回按 selectedPlan 在套餐表里找。
  function qrOrderedPlan() {
    const p = orderResult?.plan;
    if (p && (p.label || p.name || p.price != null)) {
      return { label: p.label || p.name || p.id || "", price: p.price };
    }
    const f = Array.isArray(plans) ? plans.find((x) => x.id === selectedPlan) : null;
    return { label: f?.label || f?.name || "", price: f?.price };
  }

  // v5.9.66 改版: 三档包 500/1500/5000 (旧 700/3000/7500 停售兼容), 到账提示按包 ID 给真实条数
  const PACK_BONUS = { pack500_std: 500, pack1500_pro: 1500, pack5000_unl: 5000, pack700_std: 700, pack3000_pro: 3000, pack7500_unl: 7500, pack700: 700 };
  // 12-01 定价终令: 单一加油包 ¥19.9/500, 可购数量 1-99 → 到账提示 = 单包条数 × 数量
  function packCreditNote(planId, qty) {
    const n = PACK_BONUS[String(planId || "")];
    const q = Math.max(1, parseInt(qty, 10) || 1);
    return n ? `加油包已到账 +${(n * q).toLocaleString("en-US")} 条` : "加油包已到账";
  }
  // 加油包对账: 客户端是唯一的入账方 (服务端回调只把订单标 PAID)。
  //   旧码只在支付弹窗的 5s 轮询里查 orders → 客户付完立刻关软件/断电, 这张单永远不到账。
  //   所以登录成功与每次进套餐页都补一次对账 (pay_get_orders 内部按订单 Id 幂等)。
  async function reconcilePacks() {
    try {
      await invoke("pay_get_orders");
      await refreshQuota();
    } catch (_) { /* 未登录/网络不通: 静默, 下次再对账 */ }
  }

  // 老板 8/26 20:19+ 拍板: webhook 失效时让老板主动 reconcile
  async function forceCheckPaid() {
    if (!orderResult?.trade_no) return;
    payForcing = true;
    try {
      // 1) 直接拉取 orders (顺带触发加油包入账)
      let my = null;
      try {
        const ro = await invoke("pay_get_orders");
        const orders = ro?.data?.orders ?? ro?.orders ?? [];
        my = orders.find((o) => o.HupijiaoTradeNo === orderResult.trade_no) || null;
        if (my) payOrderStatus = my.Status || "UNKNOWN";
      } catch (_) {}
      // 2) 加油包: 到账判据 = 本单 PAID。加油包不动 License, active 前后一样, 不能用 active 判。
      if (String(payOrderedPlanId||"").startsWith("pack")) {
        if (my && my.Status === "PAID") {
          payOrderStatus = "ACTIVATED";
          closeQrDialog();
          authNote = packCreditNote(payOrderedPlanId, payPackQty);
          await refreshQuota();
        } else {
          authNote = `支付处理中, 尚未到账。支付成功后自动入账, 无需其他操作。`;
        }
        return;
      }
      // 3) 主动刷新 license 缓存 + 重新查询 account
      try { await invoke("license_refresh"); } catch (_) {}
      await refreshAccount();
      // 到账判据 = plan 或到期时间相对下单基线发生变化 (老逻辑只看 active → 续费客户一点就误报成功)
      const changed = account?.plan !== payBaselinePlan || (account?.expires_at || "") !== payBaselineExpires;
      if (account?.active && (changed || !payBaselineActive)) {
        payOrderStatus = "ACTIVATED";
        closeQrDialog();  // 审计必修1: 关弹窗必须连轮询定时器一起收 (否则孤儿轮询 3 请求/5s 永续空转)
        authNote = payBaselineActive
          ? "支付成功! 套餐已续费/升级, 额度与有效期已刷新"
          : "支付成功! 套餐已激活";
        refreshQuote();
      } else {
        authNote = `已扣款, 但云端尚未确认激活。如微信账单已扣款, 请联系客服手动处理。`;
      }
    } finally {
      payForcing = false;
    }
  }

  // 老板 9/6 修: 统一关闭入口 — 顺手收掉轮询定时器 (老代码弹窗关了轮询永远空转)
  function closeQrDialog() {
    if (qrTimer) { clearInterval(qrTimer); qrTimer = null; }
    showQrDialog = false;
  }

  // 9/23 审计: 订单状态原来是裸英文 (PENDING/PAID...), 客户可见文案禁英文红线
  function payStatusCn(s) {
    return ({ PENDING: "待支付", UNPAID: "待支付", PAID: "已支付", ACTIVATED: "已激活", FAILED: "下单失败", SUCCESS: "已支付" })[s] || s;
  }

  async function buyPlan(planId, qty) {
    if (payBusy) return;  // 老板 9/6 修: 防连点重复建单
    payBusy = true; authErr = "";
    // 12-01 定价终令: 加油包数量 (仅 pack* 有意义; 订阅单不传)
    const packQty = String(planId || "").startsWith("pack") ? (Math.max(1, Math.min(99, parseInt(qty, 10) || 1))) : undefined;
    payPackQty = packQty || 1;
    try {
      // 老板 9/6 修: 先收掉上一张单的轮询定时器 (重复点购买会叠定时器)
      if (qrTimer) { clearInterval(qrTimer); qrTimer = null; }
      const r = await invoke("pay_create_order", { plan: planId, qty: packQty ?? null });
      orderResult = r?.data ?? r;
      // M3 基线快照: 续费/升级老板付款前后 active 恒为 true, 不能再拿 active 当到账信号
      //   (旧逻辑"看到 active 就报到账" → 续费用户一点购买就误报成功)。到账判据 = plan 或到期时间变了
      const baselineActive = account?.active === true;
      const baselinePlan = account?.plan || "";
      const baselineExpires = account?.expires_at || "";
      // 同组基线提到组件级, 供"我已付款, 强制刷新激活"复用 (旧码那条路还在看 active, 会误报成功)
      payOrderedPlanId = orderResult?.plan?.id || planId;
      payBaselineActive = baselineActive;
      payBaselinePlan = baselinePlan;
      payBaselineExpires = baselineExpires;
      qrStale = false;  // 审计建议: 下单成功才清过期标记 (失败时旧二维码保持过期态, 不假装新鲜)
      showQrDialog = true;
      payOrderStatus = "PENDING";  // 初始显示, 等待轮询更新
      payLastCheck = Date.now();
      // 启动轮询: 每 5 秒检查订单状态 (双路: verify + orders + license)
      // 老板 8/26 20:19+ 拍板: 不依赖单一信号, 三路任一显示激活即跳转
      const tradeNo = orderResult.trade_no;
      const orderCreatedAt = Date.now();
      qrTimer = setInterval(async () => {
        // 老板 9/6 修: 订单龄 > 2h 仍 PENDING → 判二维码过期。
        // 9/23 审计修: 旧码过期后照旧每 5s 发 2-3 个请求 (挂一晚上=上万请求) → 过期降为 30s 一查,
        //   迟到付款仍会被查到并报成功, 只是慢些
        if (Date.now() - orderCreatedAt > QR_MAX_AGE_MS && payOrderStatus === "PENDING") {
          qrStale = true;
          if (Date.now() - payLastCheck < 30000) return;
        }
        payLastCheck = Date.now();
        try {
          // M2: 加油包订单 → 查订单 PAID 即到账 (verify 信号对加油包无意义)
          if (String(planId||"").startsWith("pack")) {
            const o = await invoke("pay_get_orders");
            const arr = o?.data?.orders ?? o?.data ?? o?.orders ?? [];
            const hit = (Array.isArray(arr) ? arr : []).find(x => (x.HupijiaoTradeNo || x.trade_no) === tradeNo && (x.Status || x.status) === "PAID");
            if (hit) {
              payOrderStatus = "ACTIVATED";
              clearInterval(qrTimer);
              showQrDialog = false;
              authNote = packCreditNote(planId, packQty);
              await refreshQuota();
              return;
            }
            return;
          }
          // 1) 查 verify (auth 信号): 到账 = 未激活→激活, 或 plan/到期日相对基线发生变化 (M3)
          await refreshAccount();
          const changed = account?.plan !== baselinePlan || (account?.expires_at || "") !== baselineExpires;
          if (account?.active && (changed || !baselineActive)) {
            payOrderStatus = "ACTIVATED";
            clearInterval(qrTimer);
            showQrDialog = false;
            authNote = baselineActive
              ? "支付成功! 套餐已续费/升级, 额度与有效期已刷新"
              : "支付成功! 套餐已激活";
            refreshQuote();  // M3: 刷新报价区, 立即显示新档位
            return;
          }
          // 2) 查 orders: 订单级 Status (绕开 webhook 故障)
          try {
            const ro = await invoke("pay_get_orders");
            const orders = ro?.data?.orders ?? ro?.orders ?? [];
            const my = orders.find((o) => o.HupijiaoTradeNo === tradeNo);
            if (my) {
              payOrderStatus = my.Status || "UNKNOWN";
              if (my.Status === "PAID") {
                // 订单已 PAID → 主动调 license_status 触发 reconcile
                try {
                  await invoke("license_refresh");
                  await refreshAccount();
                  if (account?.active) {
                    payOrderStatus = "ACTIVATED";
                    clearInterval(qrTimer);
                    showQrDialog = false;
                    authNote = "支付成功 (订单已确认)! 套餐已激活";
                    return;
                  }
                } catch (_) {}
              }
            }
          } catch (_) {}
          // 3) 查 license (双保险, 仅对新用户首单有意义 — 已有订阅者 lic+active 恒真,
          //    老板 9/10 实证: 没付款 5 秒后被这条假报"支付成功"关弹窗。同 path 1 的到账判据)
          try {
            const rl = await invoke("pay_get_license");
            const lic = rl?.data?.license ?? rl?.license;
            if (lic && (changed || !baselineActive)) {
              try {
                await invoke("license_refresh");
                await refreshAccount();
                if (account?.active && (account?.plan !== baselinePlan || (account?.expires_at || "") !== baselineExpires)) {
                  payOrderStatus = "ACTIVATED";
                  clearInterval(qrTimer);
                  showQrDialog = false;
                  authNote = baselineActive ? "支付成功! 套餐已续费/升级" : "支付成功! 套餐已激活";
                  refreshQuote();
                  return;
                }
              } catch (_) {}
            }
          } catch (_) {}
          payLastCheck = Date.now();
        } catch (e) { /* ignore */ }
      }, 5000);
    } catch (e) {
      // M3: 拒单原因是服务端 message (降级/缩周期/抵扣防亏) — 提取人话, 不把 JSON 甩老板脸上
      const es = String(e);
      const mm = es.match(/"message"\s*:\s*"([^"]+)"/);
      authErr = mm ? "无法下单: " + mm[1] : "下单失败: " + es;
      refreshQuote();  // 若因订阅状态变化被拒, 重拉报价刷新按钮态
    } finally {
      payBusy = false;
    }
  }

  // 启动时: 先查登录状态 (8/25 老板拍板 v4: 不写死 phone, 用 auth_status 检测)
  $effect(() => {
    (async () => {
      try {
        const s = await invoke("auth_status");
        // s = { logged_in, has_phone, has_jwt, jwt_valid, jwt_age_hours, phone, remember_until, remember_active }
        if (s?.logged_in) {
          // 已登录 → 直接 refresh account 拿套餐
          authed = true;
          authPhone = s.phone || "";
          if (s?.remember_until) {
            rememberDaysLeft = Math.max(0, Math.round((s.remember_until - Date.now() / 1000) / 86400));
          }
          await refreshAccount();
        } else if (s?.remember_active) {
          // v5.3.1 老板 8/26 拍板: 记住密码有效 → 自动登录
          // A45: 自动登录期间先收小窗 (失败要停在登录页), 成功再恢复主窗
          invoke("set_login_mode", { login: true }).catch(() => {});
          authPhone = s.phone || "";
          authPhoneInput = s.phone || "";
          authPwdInput = "";  // 密码由 Rust 端从 config.json 读取
          if (s?.remember_until) {
            rememberDaysLeft = Math.max(0, Math.round((s.remember_until - Date.now() / 1000) / 86400));
          }
          authNote = `已记住账号 (${rememberDaysLeft} 天后过期), 自动登录中...`;
          authView = "login";
          try {
            // auth_remember_login 让 Rust 读 config.json 里的 phone+password 自动 login
            await invoke("auth_remember_login");
            const s2 = await invoke("auth_status");
            if (s2?.logged_in) {
              authed = true;
              authPhone = s2.phone || "";
              // A45: 自动登录成功 → 恢复主窗尺寸
              invoke("set_login_mode", { login: false }).catch(() => {});
              await refreshAccount();
              return;
            }
          } catch (e) {
            console.error("[remember_login] fail:", e);
            authNote = "自动登录失败, 请手动登录";
          }
        } else {
          // 未登录或 JWT 失效 → 让用户登录
          authed = false;
          authPhone = s?.phone || "";
          authView = "login";
          // A45: 未登录 → 登录小窗 (Rust setup 已判过一次, 这里兜底双保险)
          invoke("set_login_mode", { login: true }).catch(() => {});
          if (s?.phone && !s?.jwt_valid) {
            authNote = "登录已过期, 请重新登录";
          }
        }
      } catch (e) {
        console.error("[auth_status] fail:", e);
        authed = false;
        invoke("set_login_mode", { login: true }).catch(() => {});
      }
      await loadPlans();
    })();
  });

  // v5.9.57 (老板 10/13 实测"点登录后卡住"修复): 登录页显示期间每 3 秒复查一次后端登录状态。
  //   背景: 登录状态只在启动时查一次 ($effect 不重跑), 而后台自动重登 (ensure_token → login_inner)
  //   成功后只写 state/config, 不会通知前端 → 后端已登录、UI 永远停在登录页, 客户以为软件卡死。
  //   修法: 只要还停在登录页就轮询 auth_status, 一旦后端真登录了立即自动进主界面;
  //   登录页用户正在手输账号密码时 (authBusy 或有输入) 不抢跳, 只在空置时自动接管。
  let authWatchdogStop = null;
  function startAuthWatchdog() {
    if (authWatchdogStop) return;  // 已在跑
    let stopped = false;
    authWatchdogStop = () => { stopped = true; };
    (async () => {
      while (!stopped) {
        await new Promise(r => setTimeout(r, 3000));
        if (stopped) return;
        if (authed || authBusy) continue;  // 已进主界面 / 正在手动登录中 → 不动
        if (authPhoneInput || authPwdInput) continue;  // 客户正在手输 → 不抢
        try {
          const s = await invoke("auth_status");
          if (s?.logged_in && !authed) {
            authed = true;
            authPhone = s.phone || "";
            authNote = "";
            authErr = "";
            invoke("set_login_mode", { login: false }).catch(() => {});
            refreshAccount().catch(e => console.error("[watchdog refreshAccount]", e));
          }
        } catch (e) {
          console.error("[auth_watchdog] fail:", e);
        }
      }
    })();
  }
  $effect(() => {
    if (!authed) startAuthWatchdog();
  });

  // 用户选择最小化/退出
  async function chooseClose(action) {
    closeDialog = false;
    try {
      // 勾了"记住选择" → 保存偏好, 下次点 X 直接执行不弹窗
      if (closeRemember) {
        await invoke("set_close_behavior", { behavior: action });
      }
      await invoke("close_confirm", { action });
    } catch (e) {
      console.error("close_confirm failed:", e);
    }
  }

  async function refreshWechat() {
    wechatPids = await invoke("find_wechat_pids");
    wechatOk = wechatPids.length > 0;
    // v5.9.10: 微信进程回来了 = 用户已把窗口打开 → 清掉托盘强提醒 (红条/弹窗一起收)
    //   注意: 判据用 wechatOk (进程存在), 与"窗口被收进托盘"是两件事 —— 但托盘态下
    //   窗口不可见时 pids 仍在, 所以真正的复位靠后端的 clear_tray_notice_flag 那一侧;
    //   这里只在明确拿到 pids 且用户已交互后收敛 UI, 避免红条永久挂着。
    if (wechatTrayNeeded && wechatPids.length > 0) {
      // 保留 10 秒缓冲: 刚点开微信时先别急着撤条, 让用户看到"已恢复"再消失
      setTimeout(() => { wechatTrayNeeded = false; trayDialogShown = false; trayDialog = false; }, 10000);
    }
  }

  // 老板 8/25 17:45+ 拍板: 校准按钮完全移除, 用 silentCalibrate 替代 (后台静默)
  // 旧 calibrate() 函数已删除 (用户手动调用版本)

  // v5.4.4 (老板 8/29 13:01+ 铁令): 函数名去 audio 字样 (exe 内嵌 JS 字符串会暴露)
  // ── v5.9.29 (老板 9/24 拍板"全部修复" #3): 点「开始运行」时补授权 ──
  //   静默安装 (setup /S) 会把安装器完成页那次"唯一的 UAC 机会"整体跳过 (设计如此:
  //   后台不弹管理员窗), 兜底按钮又容易被无视 —— 王某机就是这么停在"从没真授权"状态,
  //   旧判据下每条回复撞红线漏发。修法: 用户点「开始运行」= 明确声明要让 AI 干活,
  //   此刻档案缺失就先一张说明窗、再发那**唯一一次** UAC。取消/限流都不挡路:
  //   照常启动, 发送链自动走粘贴兜底, 横幅继续提示。
  let imeGateDlg = $state(false);
  let imeGateBusy = $state(false);
  let imeGateMsg = $state("");
  async function startBot() {
    try { imeStatus = await invoke("ime_status"); } catch (_) { imeStatus = null; }
    if (imeStatus && imeStatus.profile_ok === false) {
      imeGateMsg = "";
      imeGateDlg = true;
      return;
    }
    await doStartBot();
  }
  async function gateAuthorizeStart() {
    imeGateBusy = true;
    try {
      const r = await invoke("ime_enable");
      imeGateMsg = r === "enabled" ? "已启用 ✓ 软件会自动把打字通道准备到位, 无需重启" : "此前已启用 ✓";
    } catch (_) {
      imeGateMsg = "未完成授权 — 先照常启动, 回复会用「逐字键入」发出, 随时可再启用。";
    }
    imeGateBusy = false;
    try { imeStatus = await invoke("ime_status"); } catch (_) {}
    imeGateDlg = false;
    await loadImeStatus();
    await doStartBot();
  }
  function gatePasteStart() {
    imeGateDlg = false;
    doStartBot();
  }
  async function doStartBot() {
    try {
      // v5.9.7 (老板 9/17 "开始运行按钮好像没有作用"): 点的时候**现查一次**微信进程 ——
      //   用户常见顺序是"先开软件, 后开微信", 缓存的 pids 还是空的, 点开始运行会直接失败;
      //   现在先自查, 空就给人话提示 (不写内部术语), 不为空再启动。
      await refreshWechat();
      if (!wechatPids.length) {
        statusKind = "error";
        statusText = "没找到微信窗口，请先打开并登录微信";
        pushFlow("error", "启动", "没找到微信窗口，请先打开并登录微信");
        return;
      }
      // v5.9.10 (老板 9/18 "点击开始运行, 按钮仍然显示开始运行" 根因):
      //   前端 running 只在内存里, 挂载时从不问后端真状态; 而 webview 重挂载会把 running
      //   重置为 false, 后端却仍在跑 (9/18 10:48 实测: trigger_status=running / polls=9275,
      //   界面却显示"已停止")。于是点按钮 → 后端拒"已在运行" → 走 catch → 只报失败、
      //   不修正 running → 按钮永远卡在"开始运行", 老板怎么点都不动。
      //   修: 启动前先对账 —— 后端已在跑就直接把界面同步成运行态, 不重复启动、不报假失败。
      // MERGE 阶段3: 对账/启动全走 monitor_* (单引擎双开关)。旧 trigger_status 判不得
      //   双端态 —— 企微在跑时它也返回 running, 拿它给个微线对账会把没开的个微标成已开。
      const lines = await invoke("monitor_lines");
      const wxLine = (lines || []).find((l) => l.target === "weixin");
      if (wxLine) {
        running = true;
        wxAttached = !!wxLine.attached;
        statusKind = "idle";
        statusText = wxAttached ? "正在等待消息..." : "已开启 · 等微信窗口打开";
        pushFlow("success", "启动", "消息识别已在运行");
        return;
      }
      await invoke("monitor_start", { target: "weixin" });
      // 以后端为准回读挂接态 (返回值可能是 already-active 竞态, attached 真值只认 monitor_lines)
      await syncLines();
      running = true;
      statusKind = "idle";
      statusText = wxAttached ? "正在等待消息..." : "已开启 · 等微信窗口打开";
      // 老板 8/28 07:12+ 拍板 E7: 启动成功 → 推一条 flow 项
      pushFlow("success", "启动", wxAttached ? "消息识别已启动" : "微信监控已开启, 等微信窗口打开后自动接上");
    } catch (e) {
      // v5.9.10: 后端已经在跑 (前端状态漏同步) 不是真失败 —— 同步成运行态, 否则界面
      //   永远停在"已停止" (9/18 老板实报的正是这个)。
      if (/已经在运行中/.test(String(e))) {
        running = true;
        statusKind = "idle";
        statusText = "正在等待消息...";
        pushFlow("success", "启动", "消息识别已在运行");
        return;
      }
      statusKind = "error";
      statusText = "启动失败: " + errText(e);
      pushFlow("error", "启动", "启动失败: " + errText(e));
    }
  }

  async function stopBot() {
    try {
      // MERGE 阶段3: monitor_stop 只摘个微线 —— 企微开关还开着时引擎照跑 (旧 trigger_stop
      //   会连企微一起停, 双端形态下等于误关另一条线)。
      await invoke("monitor_stop", { target: "weixin" });
      running = false;
      wxAttached = false;
      statusKind = "idle";
      statusText = wcOn ? "个人微信已停止 · 企业微信仍在监控" : "已停止运行";
      // 老板 8/28 07:12+ 拍板: 停止成功 → 推一条 flow 项 (后端 main_loop.rs:138 也会发 Waiting "已停止运行", 5秒节流内合并为 1 条)
      pushFlow("idle", "停止", "消息识别已停止");
    } catch (e) {
      statusKind = "error";
      statusText = "停止失败: " + errText(e);
      pushFlow("error", "停止", "停止失败: " + errText(e));
    }
  }

  // ── MERGE-20261130 阶段3: 企业微信线开关 (与个微同引擎同额度同规则体系, 老板 11-30 合并令) ──
  // 12-01 定价终令 C21: 企微功能 = 专业版/畅享版专属。68 标准月卡 → 卡片灰显,
  //   点击不直接开, 先弹升级提示 (仿快递查询 requirePro 模式; 后端 monitor_start 还有硬闸兜底)。
  const wecomLocked = $derived(quota && !["专业版", "畅享版"].includes(quota.tier));
  async function startWecom() {
    if (wcBusy) return;
    if (wecomLocked) {
      const go = confirm("企业微信自动回复是专业版 / 畅享版功能。\n\n当前账号: " + (quota?.tier || "标准版") + "。是否前往升级？");
      if (go) page = "plans";
      return;
    }
    wcBusy = true;
    try {
      await invoke("monitor_start", { target: "wecom" });
      await syncLines(); // wcOn/wcAttached 以后端为准
      pushFlow("success", "企业微信", wcAttached ? "企业微信监控已启动" : "企业微信监控已开启, 等企业微信窗口打开后自动接上");
    } catch (e) {
      pushFlow("error", "企业微信", "企业微信启动失败: " + errText(e));
      await syncLines();
    } finally {
      wcBusy = false;
    }
  }
  async function stopWecom() {
    if (wcBusy) return;
    wcBusy = true;
    try {
      await invoke("monitor_stop", { target: "wecom" });
      wcOn = false;
      wcAttached = false;
      pushFlow("idle", "企业微信", "企业微信监控已停止");
    } catch (e) {
      pushFlow("error", "企业微信", "企业微信停止失败: " + errText(e));
      await syncLines();
    } finally {
      wcBusy = false;
    }
  }
  // 12-02 (老板令「在顶部加一个总开关, 可以同时控制两个」): 一键起停双端监控。
  //   复用既有 startBot/stopBot/startWecom/stopWecom 状态机 —— IME 授权闸、C21 升级闸、
  //   后端对账全在那些函数里, 本函数只做编排; allBusy 防总开关自身连点 (C14)。
  let allBusy = $state(false);
  async function toggleAll() {
    if (allBusy || wcBusy) return;
    allBusy = true;
    try {
      if (running || wcOn) {
        if (running) await stopBot();
        if (wcOn) await stopWecom();
        statusKind = "idle";
        statusText = "已停止运行";
      } else {
        // v5.9.88-pre (老板拍板「隐藏线不参与启动」): 个微已隐藏 → 跳过个微直起企微;
        //   企微已隐藏 → 全部开始就只起个微。两线皆藏 (常规被 hideLine 拦, 防御) 不动作。
        if (lineUi.wxH) {
          if (lineUi.wcH) return;
          await startWecom();
          return;
        }
        // 两条都停 → 先起个微 (可能弹 IME 授权窗, 弹了即止等老板拍板), 再起企微
        await startBot();
        await syncLines();
        if (!running) return; // 个微没真起来 (闸未过/没找到窗口) → 不动企微
        if (lineUi.wcH) return; // 企微已隐藏: 个微已起, 本次"全部开始"到此为止
        if (wecomLocked) {
          notify("企业微信自动回复需升级专业版 / 畅享版 — 已先开始个人微信监控", "ok");
          return;
        }
        await startWecom();
      }
    } finally {
      allBusy = false;
    }
  }
  // 以后端为准对账两条线 (开关态 + 挂接态)。后端 ACTIVE_LINES 是唯一真相:
  //   窗口没开时线在"已开启待挂接"态, 心跳补挂后 attached 转真 —— 5s 轮询自然跟上。
  async function syncLines() {
    try {
      const lines = await invoke("monitor_lines");
      const wx = (lines || []).find((l) => l.target === "weixin");
      const wc = (lines || []).find((l) => l.target === "wecom");
      running = !!wx;
      wxAttached = !!wx && !!wx.attached;
      wcOn = !!wc;
      wcAttached = !!wc && !!wc.attached;
    } catch (_) { /* IPC 偶发失败: 保留当前显示, 下轮轮询再对账 */ }
  }

  // 老板 8/28 07:12+ 拍板: 启动/停止/手动等场景手动推一条 flow 项 (后端 stage 留空, kind 直接给)
  function pushFlow(kind, stageLabelText, text) {
    flow = [
      { _id: ++flowSeq, time: new Date().toLocaleTimeString("zh-CN", { hour12: false }),
        kind, stage: "", chat: "", text },
      ...flow
    ].slice(0, 8);
  }

  // v5.4.1 老板 8/27 21:00+ P0: 立即回复按钮 5s 节流 (后端按端分桶 gate + 前端按钮变灰)
  // 阶段三: 两端各一张卡各带一个「立即回复」, 冷却互不影响 (双端并发监控要求)。
  let runNowCooldown = $state({ weixin: 0, wecom: 0 }); // 剩余秒数, 0=可点
  async function runNow(target = "weixin") {
    if (runNowCooldown[target] > 0) return;
    if (target === "wecom" && wecomLocked) {
      const go = confirm("企业微信自动回复是专业版 / 畅享版功能。是否前往升级？");
      if (go) page = "plans";
      return;
    }
    const label = target === "wecom" ? "企业微信" : "个人微信";
    try {
      await invoke("run_now", { target });
      statusKind = "working";
      statusText = "正在立即回复...";
      pushFlow("working", "手动", label + "立即回复已触发");
      runNowCooldown = { ...runNowCooldown, [target]: 5 };
      const tick = setInterval(() => {
        if (runNowCooldown[target] <= 1) {
          runNowCooldown = { ...runNowCooldown, [target]: 0 };
          clearInterval(tick);
        } else {
          runNowCooldown = { ...runNowCooldown, [target]: runNowCooldown[target] - 1 };
        }
      }, 1000);
    } catch (e) {
      statusKind = "error";
      statusText = "立即回复失败: " + errText(e);
      pushFlow("error", "手动", label + "立即回复失败: " + errText(e));
    }
  }

  async function loadPersonas() {
    personas = await invoke("persona_list");
    activePersona = await invoke("persona_active");
  }

  // A19: setPersona/deletePersona 已随"人设组删除"移除 — 人设切换唯一入口 = 方案卡"人设 ▾"
  //      (persona_set_active 命令保留, A17 的 pack_* 守卫继续生效)

  async function refreshKb() {
    kbGeneral = await invoke("kb_list");
    kbAuto = await invoke("kb_auto_list");
    loadKbStaleCount();   // F2: KB 条目增删/采纳/编辑后同步时效提醒数
  }

  // ── F1 会话导出 (契约: history_export_csv → 路径字符串 | reject; open_exports_dir) ──
  async function exportHistory() {
    if (exportBusy) return;
    exportBusy = true;
    exportPath = "";
    exportNote = "";
    try {
      const p = await invoke("history_export_csv");
      exportPath = String(p || "");
    } catch (e) {
      exportNote = "导出失败: " + errText(e);
    } finally {
      exportBusy = false;
    }
  }
  async function openExportsDir() {
    try { await invoke("open_exports_dir"); } catch (e) { console.error("[open_exports_dir] 失败:", e); }
  }

  // ── F2 KB 时效提醒 (契约: kb_stale_count → number; kb_stale_ack_all → 处理条数) ──
  async function loadKbStaleCount() {
    try { kbStaleCount = Number(await invoke("kb_stale_count")) || 0; }
    catch (e) { console.log("[kb_stale] count fail:", e); kbStaleCount = 0; }
  }
  async function ackAllStale() {
    if (kbStaleBusy) return;
    kbStaleBusy = true;
    try {
      const n = await invoke("kb_stale_ack_all");
      kbStaleNote = Number(n) > 0 ? `已标记 ${n} 条为已核对` : "";
      await loadKbStaleCount();
      await refreshKb();
    } catch (e) {
      kbStaleNote = "标记失败: " + errText(e);
    } finally {
      kbStaleBusy = false;
      if (kbStaleNote) setTimeout(() => { if (kbStaleNote.startsWith("已标记")) kbStaleNote = ""; }, 4000);
    }
  }

  // ── F4 KB 冲突检测 (契约: kb_conflict_list → [{id,new_q,new_a,old_q,old_a,sim}];
  //      kb_conflict_resolve {id, action: keep_new|keep_old|keep_both} → 剩余数) ──
  async function loadKbConflicts() {
    try { kbConflicts = (await invoke("kb_conflict_list")) || []; }
    catch (e) { console.log("[kb_conflict] list fail:", e); kbConflicts = []; }
  }
  async function resolveConflict(c, action) {
    if (kbConflictBusyId !== null) return;
    kbConflictBusyId = c.id;
    kbConflictNote = "";
    try {
      const remain = await invoke("kb_conflict_resolve", { id: c.id, action });
      kbConflictNote = typeof remain === "number" ? `已处理，剩余 ${remain} 条待裁决` : "已处理";
      await loadKbConflicts();
      await refreshKb();
    } catch (e) {
      kbConflictNote = "处理失败: " + errText(e);
    } finally {
      kbConflictBusyId = null;
      if (kbConflictNote) setTimeout(() => { if (kbConflictNote.startsWith("已处理")) kbConflictNote = ""; }, 4000);
    }
  }

  async function loadKb() {
    try { await invoke("kb_load", { path: "data/kb_general.json" }); } catch (e) { console.log(e); }
    await refreshKb();
  }

  // ── 行业套包 (kb_pack) ──
  // 拉取可用包列表 (后端已带 active 标记, 无需单独再查 kb_pack_active)
  async function loadKbPacks() {
    try {
      kbPacks = await invoke("kb_pack_list_available");
      const si = await invoke("kb_pack_state_info");   // A19
      kbPackOverrides = si.overrides ?? {};
      kbGenericPersona = si.generic_persona ?? null;
    } catch (e) {
      console.log("[kb_pack] list fail:", e);
      kbPacks = [];
    }
  }

  // ── A19 方案卡: 人设是方案的属性 ──
  function personaName(pid) {
    if (!pid) return "";
    const p = personas.find(x => x.id === pid);
    return p ? p.name : pid;
  }

  // 方案当前生效人设 id (通用方案 / 行业方案; 覆盖优先于包内置)
  function planPersonaId(dlg) {
    if (!dlg) return null;
    if (dlg.kind === "generic") return kbGenericPersona || "pack_common";
    if (kbPackOverrides[dlg.industry]) return kbPackOverrides[dlg.industry];
    const p = kbPacks.find(x => x.industry === dlg.industry);
    return p?.persona_id || null;
  }

  function editDlgPersona() {
    if (!packPersonaDlg) return;
    const pid = planPersonaId(packPersonaDlg);
    const obj = personas.find(x => x.id === pid);
    if (!obj) { notify("当前方案没有可编辑的人设", "err"); return; }
    const ap = packPersonaDlg.kind === "generic" ? "generic" : packPersonaDlg.industry;
    if (obj.id.startsWith("user_")) openPersonaEditor(obj, ap);
    else copyPersona(obj, ap);   // 内置/包内置 → 复制为自定义再改, 保存后自动应用
    packPersonaDlg = null;
  }

  async function pickDlgPersona(pid) {
    if (!packPersonaDlg) return;
    try {
      if (packPersonaDlg.kind === "generic") {
        await invoke("kb_pack_set_generic_persona", { presetId: pid });
      } else {
        await invoke("kb_pack_set_persona", { industry: packPersonaDlg.industry, presetId: pid });
      }
      packPersonaDlg = null;
      await loadKbPacks();
      await loadPersonas();
      kbPackNote = "已切换方案人设";
    } catch (e) { notify("设置失败: " + errText(e), "err"); }
  }

  async function resetDlgPersona() {
    if (!packPersonaDlg || packPersonaDlg.kind !== "industry") return;
    try {
      await invoke("kb_pack_reset_persona", { industry: packPersonaDlg.industry });
      packPersonaDlg = null;
      await loadKbPacks();
      await loadPersonas();
      kbPackNote = "已恢复包默认人设";
    } catch (e) { notify("恢复失败: " + errText(e), "err"); }
  }

  async function removeDlgCustom(pid) {
    if (!confirm(`删除自定义人设 "${personaName(pid)}"?`)) return;
    try {
      await invoke("persona_delete_custom", { id: pid });
      await loadPersonas();
    } catch (e) { notify("删除失败: " + errText(e), "err"); }
  }

  function newDlgCustom() {
    if (!packPersonaDlg) return;
    newPersona(packPersonaDlg.kind === "generic" ? "generic" : packPersonaDlg.industry);
    packPersonaDlg = null;
  }

  // v5.6.1 (老板 9/7 ③): 人设两按钮合一 — "人设"弹层内直接展示该风格的说话示例
  function packPersonaExamples() {
    if (!packPersonaDlg) return [];
    if (packPersonaDlg.kind === "generic") return weikeGenericExamples || [];
    const p = kbPacks.find((x) => x.industry === packPersonaDlg.industry);
    return p?.persona_examples || [];
  }

  onDestroy(() => {
    if (learnTimer) clearInterval(learnTimer);
    if (voicePollTimer) clearInterval(voicePollTimer);
    if (qyPendTimer) clearInterval(qyPendTimer); // v5.9.51: 企微两段式验证轮询也要注销
  });

  async function applyKbPack(p) {
    if (p.active || kbPackBusy) return;
    if (!confirm("切换行业套包会立即生效，并启用该行业的推荐客服人设，继续？")) return;
    kbPackBusy = true;
    kbPackNote = "";
    try {
      const n = await invoke("kb_pack_apply", { industry: p.industry });
      kbPackNote = `已加载 ${n} 条「${p.name}」行业话术`;
      await loadKbPacks();
      await loadPersonas();   // 后端 apply 会切换 active persona, 前端跟着刷新
      await refreshKb();      // KB 列表(条目数)也需刷新
    } catch (e) {
      kbPackNote = "启用失败: " + errText(e);
    } finally {
      kbPackBusy = false;
    }
  }

  async function unloadKbPack() {
    if (kbPackBusy) return;
    if (!confirm("切换到通用基础方案？话术与人设将一并切换，继续？")) return;
    kbPackBusy = true;
    kbPackNote = "";
    try {
      await invoke("kb_pack_unload");
      kbPackNote = "已切换到通用基础方案";
      await loadKbPacks();
      await loadPersonas();
      await refreshKb();
    } catch (e) {
      kbPackNote = "切换失败: " + errText(e);
    } finally {
      kbPackBusy = false;
    }
  }

  // ── A13-2: AI 建议 (kb_suggest) ──
  async function loadSuggestions() {
    try {
      kbSuggestions = await invoke("kb_suggest_list");
    } catch (e) {
      console.log("[kb_suggest] list fail:", e);
      kbSuggestions = [];
    }
  }

  // last_seen (unix 秒) → 今天/昨天/N天前
  function sugRelTime(ts) {
    if (!ts) return "";
    const days = Math.floor((Date.now() / 1000 - ts) / 86400);
    if (days <= 0) return "今天";
    if (days === 1) return "昨天";
    return `${days}天前`;
  }

  // AI 回复超 60 字截断, 全文放 title hover 查看
  function sugTrunc(a) {
    return a && a.length > 60 ? a.slice(0, 60) + "…" : a;
  }

  async function adoptSuggestion(s) {
    if (adoptingId !== null) return;
    adoptingId = s.id;
    kbSugNote = "";
    try {
      const n = await invoke("kb_suggest_adopt", { id: s.id });
      kbSugNote = `已加入知识库，auto 库共 ${n} 条`;
      await loadSuggestions();
      await refreshKb();   // KB 条目列表会多出"采纳建议"分类
    } catch (e) {
      kbSugNote = "采纳失败: " + errText(e);
    } finally {
      adoptingId = null;
    }
  }

  async function ignoreSuggestion(s) {
    if (adoptingId !== null) return;
    kbSugNote = "";
    try {
      await invoke("kb_suggest_ignore", { id: s.id });
      kbSuggestions = kbSuggestions.filter(x => x.id !== s.id);
      await loadSuggestions();
    } catch (e) {
      kbSugNote = "忽略失败: " + errText(e);
    }
  }

  // ── A16(老板 9/3 拍板): 套包条目编辑 (写回 industry_x.json, .kwbak 自动备份) ──
  async function openPackEditor(p) {
    try {
      // v5.9.92: 方案话术 + 该方案挂载的业务知识库 (老板 12-10 拍板 A 方案 = A 人设 + A 知识库)
      const [entries, biz] = await Promise.all([
        invoke("kb_pack_entries", { industry: p.industry }),
        invoke("kb_business_list", { industry: p.industry }),
      ]);
      packEditor = { industry: p.industry, name: p.name, entries, businessEntries: biz, note: "" };
    } catch (e) {
      kbPackNote = "读取条目失败: " + errText(e);
    }
  }

  async function reloadPackEditor() {
    if (!packEditor) return;
    try {
      const [entries, biz] = await Promise.all([
        invoke("kb_pack_entries", { industry: packEditor.industry }),
        invoke("kb_business_list", { industry: packEditor.industry }),
      ]);
      packEditor.entries = entries;
      packEditor.businessEntries = biz;
      await loadKbPacks();                       // 卡片上的条目数同步
      await refreshKb();                          // 激活包改动影响命中, KB 计数同步
    } catch (e) {
      if (packEditor) packEditor.note = "刷新失败: " + errText(e);
    }
  }

  // v5.9.92: 方案挂载的业务知识库 (激活该方案时才生效; "教 AI 一条知识"也默认存这里)
  async function addBizEntry() {
    if (!packEditor) return;
    const q = prompt("业务知识问题 (客户会怎么问)");
    if (q == null || !q.trim()) return;
    const a = prompt("业务知识答案");
    if (a == null || !a.trim()) return;
    try {
      await invoke("kb_business_add", { industry: packEditor.industry, q: q.trim(), a: a.trim(), scope: null });
      if (packEditor) packEditor.note = "业务知识已添加并生效";
      await reloadPackEditor();
    } catch (err) {
      if (packEditor) packEditor.note = "添加失败: " + err;
    }
  }

  async function editBizEntry(e) {
    if (!packEditor) return;
    const newA = prompt(`编辑业务知识答案\n问题: ${e.q}`, e.a);
    if (newA == null || !newA.trim()) return;
    try {
      await invoke("kb_business_update", { industry: packEditor.industry, q: e.q, a: newA.trim() });
      if (packEditor) packEditor.note = "业务知识已保存";
      await reloadPackEditor();
    } catch (err) {
      if (packEditor) packEditor.note = "保存失败: " + err;
    }
  }

  async function deleteBizEntry(q) {
    if (!packEditor) return;
    if (!confirm(`从「${packEditor.name}」删除业务知识 "${q}"?`)) return;
    try {
      await invoke("kb_business_remove", { industry: packEditor.industry, q });
      if (packEditor) packEditor.note = "已删除";
      await reloadPackEditor();
    } catch (err) {
      if (packEditor) packEditor.note = "删除失败: " + err;
    }
  }

  async function importBizKb() {
    if (!packEditor) return;
    if (!confirm(`导入会替换「${packEditor.name}」的整个业务知识库 (当前 ${packEditor.businessEntries.length} 条会被清掉), 继续?`)) return;
    try {
      const sel = await open({ multiple: false, filters: [{ name: "知识库 JSON", extensions: ["json"] }] });
      if (!sel) return;
      const n = await invoke("kb_business_import_file", { industry: packEditor.industry, path: sel, fromDialog: true });
      if (packEditor) packEditor.note = `已导入 ${n} 条 (整库替换)`;
      await reloadPackEditor();
    } catch (err) {
      if (packEditor) packEditor.note = "导入失败: " + err;
    }
  }

  async function exportBizKb() {
    if (!packEditor) return;
    if (packEditor.businessEntries.length === 0) {
      if (packEditor) packEditor.note = "没有可导出的业务知识";
      return;
    }
    try {
      const sel = await open({
        multiple: false,
        save: true,
        defaultPath: `kb_industry_${packEditor.industry}.json`,
        filters: [{ name: "知识库 JSON", extensions: ["json"] }],
      });
      if (!sel) return;
      await invoke("kb_business_export_to", { industry: packEditor.industry, path: sel, fromDialog: true });
      if (packEditor) packEditor.note = "已导出";
    } catch (err) {
      if (packEditor) packEditor.note = "导出失败: " + err;
    }
  }

  function splitKw(str) {
    return String(str).split(/[,，、]/).map(s => s.trim()).filter(Boolean);
  }

  async function editPackEntry(e) {
    if (!packEditor) return;
    const newA = prompt(`编辑答案\n问题: ${e.q}`, e.a);
    if (newA == null || !newA.trim()) return;
    const kwStr = prompt("编辑触发关键词 (逗号分隔, 越短越易命中)", e.keywords.join(","));
    if (kwStr == null) return;
    const kwList = splitKw(kwStr);
    if (kwList.length === 0) { packEditor.note = "关键词不能为空"; return; }
    try {
      await invoke("kb_pack_entry_edit", { industry: packEditor.industry, q: e.q, newA: newA.trim(), newKeywords: kwList });
      if (packEditor) packEditor.note = "已保存并生效";
      await reloadPackEditor();
    } catch (err) {
      if (packEditor) packEditor.note = "保存失败: " + err;
    }
  }

  async function deletePackEntry(q) {
    if (!packEditor) return;
    if (!confirm(`从「${packEditor.name}」删除条目 "${q}"?\n\n写回前会自动备份 (.kwbak)`) ) return;
    try {
      await invoke("kb_pack_entry_delete", { industry: packEditor.industry, q });
      if (packEditor) packEditor.note = "已删除";
      await reloadPackEditor();
    } catch (err) {
      if (packEditor) packEditor.note = "删除失败: " + err;
    }
  }

  async function addPackEntry() {
    if (!packEditor) return;
    const q = prompt("新条目问题 (客户会怎么问)");
    if (q == null || !q.trim()) return;
    const a = prompt("新条目答案");
    if (a == null || !a.trim()) return;
    const kwStr = prompt("触发关键词 (逗号分隔, 必填)");
    if (kwStr == null) return;
    const kwList = splitKw(kwStr);
    if (kwList.length === 0) { packEditor.note = "关键词不能为空"; return; }
    try {
      await invoke("kb_pack_entry_add", { industry: packEditor.industry, q: q.trim(), a: a.trim(), keywords: kwList, category: null });
      if (packEditor) packEditor.note = "已添加";
      await reloadPackEditor();
    } catch (err) {
      if (packEditor) packEditor.note = "添加失败: " + err;
    }
  }

  // v3.1 老板 8/28 拍"完整全部执行并检验": 联系人画像
  // 9/20 手动挡: 弹窗打开期间暂停轮询 —— 画像列表按 updated_at 排序, 轮询一刷新行就跳位,
  //   老板正要点某个联系人时列表自己变 = "每点一下就变"观感的来源之一; 弹窗是模态, 停刷新无副作用。
  async function refreshProfiles() {
    if (profileEditing) return;
    try {
      profiles = await invoke("profiles_list");
    } catch (e) { console.error("refreshProfiles fail", e); }
  }

  // 9/20 手动挡: 允许清空 (空串 = 清除补充, 后端 profile_set_user 原样写空)
  async function saveProfileUser() {
    if (!profileEditing) return;
    const text = profileUserInput.trim();
    try {
      await invoke("profile_set_user", { chatId: profileEditing, userProfile: text });
      profileNote = text ? "已保存备注" : "已清空备注";
      await refreshProfiles();
    } catch (e) { profileNote = "保存失败: " + errText(e); }
  }

  // 9/20 手动挡: AI 画像直接保存 (可清空)。这是 ai_profile 的日常修改入口。
  async function saveProfileAi() {
    if (!profileEditing) return;
    try {
      await invoke("profile_set_ai", { chatId: profileEditing, aiProfile: profileAiInput.trim() });
      profileNote = profileAiInput.trim() ? "已保存 AI 画像" : "已清空 AI 画像";
      await refreshProfiles();
    } catch (e) { profileNote = "保存失败: " + errText(e); }
  }

  // 9/20 手动挡: 生成改为"出草稿" —— 后端生成完经 profile-draft 事件把草稿填进编辑框,
  //   不直接落盘; 老板检查/改完点"保存 AI 画像"才生效。生成中按钮禁用 (防连点重复烧配额)。
  async function refreshProfileAi(chatId) {
    if (profileGenerating) return;
    profileGenerating = true;
    profileNote = "正在生成 AI 画像草稿… (几秒, 生成完填进上方编辑框)";
    try {
      await invoke("profile_generate_ai", { chatId });
    } catch (e) {
      profileNote = "生成失败: " + errText(e);
      profileGenerating = false;
    }
  }

  // 资料页手动 KB (老板 8/27 17:14+ 拍板: 资料 = 知识库, 保存结构化文字 KB)
  async function addManualKb() {
    if (!kbQInput.trim() || !kbAInput.trim()) { kbNote = "问题和答案都不能为空"; return; }
    try {
      await invoke("kb_manual_add", { q: kbQInput.trim(), a: kbAInput.trim(), scope: kbScopeInput });
      kbQInput = ""; kbAInput = ""; kbScopeInput = "shared"; kbNote = "已保存到资料库";
      await refreshKb();
    } catch (e) { kbNote = "保存失败: " + errText(e); }
  }

  async function removeManualKb(q) {
    // v5.9.6: 删除前确认 (知识是老板一条条教出来的, 误点就没了)
    if (!confirm(`确定删除这条知识吗？\n\n问题：${q}\n\n删除后 AI 不再知道这个答案，且无法恢复。`)) return;
    try {
      await invoke("kb_manual_remove", { q });
      kbNote = "已删除";
      await refreshKb();
    } catch (e) { kbNote = errText(e); } // 终审 9/22: 删不掉不能毫无动静
  }

  // ══ v5.9.6 (老板 9/17 反馈"知识库条目不能编辑/删除") ══
  // 编辑状态: { kind: "manual"|"auto", q, sourceRef, a } — 同一时刻只编辑一条
  let kbEditing = $state(null);
  let kbEditA = $state("");
  let kbEditBusy = $state(false);

  function startEditKb(kind, q, sourceRef, a) {
    kbEditing = { kind, q, sourceRef: sourceRef || "" };
    kbEditA = a || "";
  }
  function cancelEditKb() { kbEditing = null; kbEditA = ""; }

  async function saveEditKb() {
    if (!kbEditing) return;
    const a = kbEditA.trim();
    if (!a) { kbNote = "答案不能为空"; return; }
    kbEditBusy = true;
    try {
      if (kbEditing.kind === "manual") {
        await invoke("kb_manual_update", { q: kbEditing.q, a });
      } else {
        await invoke("kb_auto_entry_update", { q: kbEditing.q, sourceRef: kbEditing.sourceRef, a });
      }
      kbNote = "已保存修改";
      cancelEditKb();
      await refreshKb();
    } catch (e) { kbNote = "保存失败: " + errText(e); }
    finally { kbEditBusy = false; }
  }

  async function removeAutoKb(q, sourceRef) {
    if (!confirm(`确定删除这条 AI 学到的知识吗？\n\n问题：${q}\n\n删除后 AI 不再使用它，且无法恢复。`)) return;
    try {
      await invoke("kb_auto_entry_remove", { q, sourceRef: sourceRef || "" });
      kbNote = "已删除";
      await refreshKb();
    } catch (e) { kbNote = errText(e); } // 终审 9/22: 删不掉不能毫无动静
  }

  async function refreshMedia() {
    mediaItems = await invoke("media_list", { purpose: "learn" });
    sendItems = await invoke("media_list", { purpose: "send" });
    try { pendingCards = await invoke("fact_pending_list"); } catch (e) { console.log("[fact] pending load fail:", e); }
  }

  // ── 素材分类筛选 ──
  // kind 归一: image/video 原样, txt/pdf/未知 → file (分类 tab 纯前端过滤)
  function mediaKindOf(m) {
    const k = String(m?.kind || "").toLowerCase();
    return (k === "image" || k === "video") ? k : "file";
  }
  function kindLabel(kf) {
    return { all: "全部", image: "图片", video: "视频", file: "文件" }[kf] || kf;
  }
  const filteredMediaItems = $derived.by(() => {
    if (mediaKindFilter === "all") return mediaItems;
    return mediaItems.filter(m => mediaKindOf(m) === mediaKindFilter);
  });
  const filteredSendItems = $derived.by(() => {
    if (mediaKindFilter === "all") return sendItems;
    return sendItems.filter(m => mediaKindOf(m) === mediaKindFilter);
  });
  // ===== A29: 事实卡核对向导 =====
  async function refreshPending() {
    try { pendingCards = await invoke("fact_pending_list"); } catch (e) { console.log("[fact] pending load fail:", e); }
  }

  async function confirmCard(id) {
    factBusyId = id;
    try {
      await invoke("fact_confirm", { id });
      factNote = "已采纳，进入知识库";
      pendingCards = pendingCards.filter((c) => c.id !== id); // 卡顿修复(12-06): 本地摘卡, 不再全量重拉
      await refreshKb();
    } catch (e) { factNote = "采纳失败: " + errText(e); }
    factBusyId = "";
    setTimeout(() => { if (factNote.startsWith("已采纳")) factNote = ""; }, 3000);
  }

  async function discardCard(id) {
    factBusyId = id;
    try {
      await invoke("fact_discard", { id });
      pendingCards = pendingCards.filter((c) => c.id !== id); // 卡顿修复(12-06): 本地摘卡
    } catch (e) { factNote = "删除失败: " + errText(e); }
    factBusyId = "";
  }

  function startEdit(c) {
    factEditing = { id: c.id, topic: c.topic, attr: c.attr, value: c.value };
  }

  async function saveEdit() {
    if (!factEditing) return;
    factBusyId = factEditing.id;
    try {
      await invoke("fact_edit", { id: factEditing.id, topic: factEditing.topic, attr: factEditing.attr, value: factEditing.value });
      factEditing = null;
      await refreshPending();
    } catch (e) { factNote = "保存失败: " + errText(e); }
    factBusyId = "";
  }

  async function discardDoc(ref) {
    try {
      const n = await invoke("fact_discard_doc", { sourceRef: ref });
      factNote = n > 0 ? `已丢弃该资料 ${n} 张未核对卡` : "";
      pendingCards = pendingCards.filter((c) => (c.source_ref || "未知来源") !== ref); // 卡顿修复(12-06): 本地整组摘卡
    } catch (e) { factNote = "丢弃失败: " + errText(e); }
  }


  // pending 卡按来源文档分组 (source_ref); 卡顿修复(12-06): 支持来源筛选
  const pendingGroups = $derived.by(() => {
    const g = new Map();
    for (const c of pendingCards) {
      const k = c.source_ref || "未知来源";
      if (factSourceFilter && factSourceFilter !== k) continue;
      if (!g.has(k)) g.set(k, []);
      g.get(k).push(c);
    }
    return [...g.entries()];
  });

  // 卡顿修复(12-06): 来源筛选下拉选项 (去重+计数) 与每组渲染上限
  const factSourceOptions = $derived.by(() => {
    const m = new Map();
    for (const c of pendingCards) {
      const k = c.source_ref || "未知来源";
      m.set(k, (m.get(k) || 0) + 1);
    }
    return [...m.entries()];
  });
  const FACT_PAGE = 20;
  function factVisible(ref, cards) {
    return factExpanded[ref] ? cards : cards.slice(0, FACT_PAGE);
  }

  // 事实卡来源显示名 (doc:/image:/历史 distill: 引用)
  function factSourceName(ref) {
    const fname = (ref.split("/").pop() || ref).replace(/^doc:/, "").replace(/^image:/, "");
    const m = ref.match(/^distill:(.+):\d+$/);
    if (!m) return fname;
    return m[1];
  }

  async function uploadMedia(purpose = "learn") {
    try {
      const sel = await open({ multiple: true });
      if (!sel) return;
      const files = Array.isArray(sel) ? sel : [sel];
      uploadBusy = true;
      let ok = 0, errs = [];
      if (purpose === "send") {
        uploadNote = "正在登记发送素材...";
        const items = [];
        for (const f of files) {
          try {
            const it = await invoke("media_upload", { srcPath: f, purpose: "send", desc: null, fromDialog: true });
            if (it) items.push(it);
            ok++;
          } catch (e) { errs.push(e); }
        }
        uploadNote = ok > 0 ? `已登记 ${ok} 份发送素材 (不参与学习)` + (errs.length ? `，${errs.length} 份失败` : "") : ("登记失败: " + (errs[0] || ""));
        await refreshMedia();
        // v5.6.1 (老板 9/7 ②): 登记成功 → AI 总结场景说明 → 弹窗核实修改
        if (items.length > 0) openSendConfirm(items);
      } else {
        // v5.7.6 老板拍板: 视频不进学习库 — 前端先挡一层 (后端 media_upload 亦拒)
        const learnFiles = files.filter((f) => !/\.(mp4|mov|avi|mkv)$/i.test(f));
        const skippedVideo = files.length - learnFiles.length;
        if (learnFiles.length === 0) {
          uploadNote = `已跳过 ${skippedVideo} 个视频: 视频不能学习。想发给客户请到"发送资料"上传`;
          uploadBusy = false;
          return;
        }
        // v5.6.1 (老板 9/7 ①): 学习进度面板 — 单份解析 10~30 秒, 之前零反馈像卡死
        let idx = 0;
        for (const f of learnFiles) {
          idx++;
          learnProgress = { total: learnFiles.length, done: idx - 1, filename: (f.split(/[\\/]/).pop() || f), tick: 0 };
          if (learnTimer) clearInterval(learnTimer);
          learnTimer = setInterval(() => {
            if (learnProgress) { learnProgress.tick += 1; learnTick = learnTick + 1; }
          }, 1000);
          uploadNote = `正在解析第 ${idx}/${learnFiles.length} 份资料并提取事实卡 (每份约 10~30 秒)...`;
          try { await invoke("media_upload", { srcPath: f, purpose: "learn", desc: null, fromDialog: true }); ok++; }
          catch (e) { errs.push(e); }
          learnProgress = { ...learnProgress, done: idx };
        }
        if (learnTimer) { clearInterval(learnTimer); learnTimer = null; }
        learnProgress = null;
        const skipNote = skippedVideo > 0 ? `，已跳过 ${skippedVideo} 个视频 (视频请到"发送资料"上传)` : "";
        uploadNote = ok > 0 ? `已提取 ${ok} 份资料的事实卡，请在下方"待核对"逐条确认` + (errs.length ? `，${errs.length} 份失败` : "") + skipNote : ("提取失败: " + (errs[0] || "无可用文本") + skipNote);
        await refreshKb();
      }
      uploadBusy = false;
      await refreshMedia();
    } catch (e) { uploadBusy = false; uploadNote = "上传失败: " + errText(e); }
  }

  // v5.6.1 (老板 9/7 ②): 发送素材场景说明 — AI 总结 + 用户弹窗核实修改
  // ── 聊天 CSV 导入蒸馏 (老板 12-05 拍板两段式②): 填本人名字 → 选文件扫描 → 勾会话 → 蒸馏 → 待核对 ──
  function splitSelfNames() {
    return csvSelfNames.split(/[,，、;；\s]+/).map((s) => s.trim()).filter(Boolean);
  }
  const csvCostEstimate = $derived.by(() => {
    const chars = csvSessions
      .filter((s) => csvSelected.includes(s.name))
      .reduce((a, s) => a + Number(s.chars || 0), 0);
    return chars === 0 ? 0 : Math.ceil(chars / 500); // 500 字 = 1 条, 与后端 limits::distill_cost_msgs 同口径
  });

  async function scanChatCsv() {
    const names = splitSelfNames();
    if (names.length === 0) {
      csvNote = "请先填你在微信里的名字 (多个用逗号隔开), 用于区分「客户问」和「你答」";
      return;
    }
    try {
      const sel = await open({ multiple: false, filters: [{ name: "聊天导出 CSV", extensions: ["csv"] }] });
      if (!sel) return;
      csvSrcPath = sel;
      csvBusy = true;
      csvNote = "正在扫描聊天导出文件...";
      csvSessions = await invoke("chat_csv_scan", { srcPath: sel, selfNames: names, fromDialog: true });
      // 老板 12-07 令「默认不选择」: 300+ 会话默认全勾会误烧几千条额度, 改默认不勾,
      //   让用户针对性勾选要导入的会话 (需要全导时点「全选」)。
      csvSelected = [];
      csvBusy = false;
      csvNote = csvSessions.length ? "扫描完成 — 勾选要导入的会话 (默认都不选, 避免误烧额度)" : "这个 CSV 里没有可蒸馏的文字会话";
    } catch (e) {
      csvBusy = false;
      csvNote = "扫描失败: " + errText(e);
    }
  }

  function toggleCsvSession(name) {
    csvSelected = csvSelected.includes(name) ? csvSelected.filter((n) => n !== name) : [...csvSelected, name];
  }
  // 老板 12-07: 默认不勾后, 给批量入口 — 全选只选「含你发言且能蒸出问答」的会话, 空会话勾了也白烧额度
  function selectAllCsvSessions() {
    csvSelected = csvSessions.filter((s) => s.has_self && s.qa_pairs > 0).map((s) => s.name);
  }
  function clearCsvSessions() { csvSelected = []; }

  async function startCsvDistill() {
    if (csvSelected.length === 0) {
      csvNote = "请至少勾选一个含你发言的会话";
      return;
    }
    csvBusy = true;
    csvProgress = null;
    csvNote = `正在蒸馏 ${csvSelected.length} 个会话 (预计 ${csvCostEstimate} 条额度, 逐块提炼中, 期间可正常使用软件)...`;
    try {
      const out = await invoke("chat_csv_distill", {
        srcPath: csvSrcPath,
        selfNames: splitSelfNames(),
        selectedSessions: csvSelected,
        fromDialog: true,
      });
      csvNote =
        `蒸馏完成: 提取 ${out.staged} 组问答对 (消耗 ${out.cost} 条额度` +
        (out.chunks_failed ? `, ${out.chunks_failed} 块失败已跳过` : "") +
        ")，请在下方\"待核对\"逐条确认";
      csvDialog = false;
      await refreshPending();
      await refreshKb();
    } catch (e) {
      csvNote = "蒸馏失败: " + errText(e);
    }
    csvBusy = false;
    csvProgress = null;
  }

  function openSendConfirm(items) {
    sendConfirmItems = items.map((it) => ({ source_ref: it.source_ref, filename: it.filename, desc: "", suggesting: true }));
    (async () => {
      for (const row of sendConfirmItems) {
        try {
          const d = await invoke("media_send_suggest_desc", { sourceRef: row.source_ref });
          row.desc = String(d || "");
        } catch (e) {
          console.log("[send_desc] suggest fail:", e);
          row.desc = "";
        }
        row.suggesting = false;
        sendConfirmItems = [...sendConfirmItems];
      }
    })();
  }

  async function saveSendConfirmAll() {
    if (!sendConfirmItems) return;
    let saved = 0, failed = 0;
    for (const row of sendConfirmItems) {
      const d = (row.desc || "").trim();
      if (!d) continue;
      try {
        await invoke("media_send_set_desc", { sourceRef: row.source_ref, desc: d });
        saved++;
      } catch (e) { failed++; console.error(e); } // 终审 9/22: 失败要计数上报, 不能静默
    }
    sendConfirmItems = null;
    await refreshMedia();
    if (saved > 0) uploadNote = `已保存 ${saved} 份场景说明 — 客户索要资料时 AI 按说明匹配该发哪份`;
    if (failed > 0) uploadNote = (uploadNote ? uploadNote + "；" : "") + `⚠ ${failed} 份保存失败，请重试`;
  }

  async function saveSendDesc(ref) {
    try {
      await invoke("media_send_set_desc", { sourceRef: ref, desc: sendDescDraft });
      editingSendRef = "";
      uploadNote = "场景说明已保存";
      await refreshMedia();
    } catch (e) { uploadNote = errText(e); } // 终审 9/22: 失败可见
  }

  // v5.38.8 (老板 9/10 拍板 A): 泛化索要兜底素材 — 客户只说"发个图片看看"没点名时发它
  async function setSendDefault(ref) {
    try {
      await invoke("media_set_default", { sourceRef: ref });
      uploadNote = "已设为默认素材";
      await refreshMedia();
    } catch (e) { uploadNote = errText(e); } // 终审 9/22: 失败可见
  }

  async function deleteMedia(ref) {
    try {
      await invoke("media_delete", { sourceRef: ref });
      uploadNote = "已删除";
    } catch (e) { uploadNote = errText(e); } // 终审 9/22: 失败可见
    await refreshMedia();
    await refreshKb();
  }

  // P1-7 (12-04 双线拆档): 两线名单全量加载 (后端按 target 参数分文件读写)
  async function loadWhitelist() {
    for (const line of ["weixin", "wecom"]) {
      try {
        const list = await invoke("wl_get", { target: line });
        wlByLine = { ...wlByLine, [line]: Array.isArray(list) ? list : [] };
      } catch (e) { listNote = errText(e); } // 终审 9/22: 读失败不能再裸抛 (boot/保存后都会调)
    }
  }

  async function loadBlacklist() {
    for (const line of ["weixin", "wecom"]) {
      try {
        const list = await invoke("bl_get", { target: line });
        blByLine = { ...blByLine, [line]: Array.isArray(list) ? list : [] };
      } catch (e) { console.log("[bl] load fail:", e); }
    }
  }

  async function addBlacklist() {
    const name = blacklistInput.trim();
    if (!name) return;
    const cur = blByLine[listLine] || [];
    if (!cur.includes(name)) blByLine = { ...blByLine, [listLine]: [...cur, name] };
    blacklistInput = "";
    await persistBlacklist("已添加并保存, 立即生效");
  }

  async function removeBlacklist(name) {
    blByLine = { ...blByLine, [listLine]: (blByLine[listLine] || []).filter((b) => b !== name) };
    await persistBlacklist("已删除并保存, 立即生效");
  }

  async function persistBlacklist(msg) {
    try {
      await invoke("bl_save", { list: blByLine[listLine] || [], target: listLine });
      listNote = msg;
    } catch (e) { listNote = "保存失败: " + errText(e); }
  }

  async function saveBlacklist() {
    // 9/21 老板报"加了白名单仍提示不在白名单": 有客户输完名字直接点「保存」,
    //   输入框里的字从不进列表 → 保存的是旧名单。输入框非空时先当作添加再存。
    const name = blacklistInput.trim();
    if (name) {
      const cur = blByLine[listLine] || [];
      if (!cur.includes(name)) blByLine = { ...blByLine, [listLine]: [...cur, name] };
      blacklistInput = "";
    }
    await persistBlacklist("「不回复」名单已保存, 立即生效");
  }

  async function addWhitelist() {
    const name = whitelistInput.trim();
    if (!name) return;
    const cur = wlByLine[listLine] || [];
    if (!cur.includes(name)) wlByLine = { ...wlByLine, [listLine]: [...cur, name] };
    whitelistInput = "";
    // 9/21 事故: 旧版「添加」只改内存, 必须再点底部「保存」才落盘 — 漏点 = 名单页
    //   看着已加、whitelist.json 没有, 重启/重挂载即丢, 拦截提示照旧。改成即时落盘
    //   + 后端热重载, 名单页顶部给可见反馈。
    await persistWhitelist("已添加并保存, 立即生效");
  }

  async function removeWhitelist(name) {
    wlByLine = { ...wlByLine, [listLine]: (wlByLine[listLine] || []).filter((w) => w !== name) };
    await persistWhitelist("已删除并保存, 立即生效");
  }

  async function persistWhitelist(msg) {
    try {
      await invoke("wl_save", { list: wlByLine[listLine] || [], target: listLine });
      listNote = msg;
    } catch (e) { listNote = "保存失败: " + errText(e); }
  }

  // ── v5.9.30 (老板 9/24 拍板): 联系人「回复策略」统一模型 ──
  //   每个人三态: 自动回 (在白名单) / 不回复 (在黑名单) / 没设置 (跟随全局开关)。
  //   命中判定与后端 whitelist.rs::is_in_whitelist 严格同向 —— 标题 contains 名单条目 (小写),
  //   绝不另起一套账 (页面上开着 = 引擎里真的会回)。
  // P1-5 (12-04 双线隔离): chat_id 新格式 `wechat:{line}:{name}`, 旧格式 `wechat:{name}` (归个微)。
  //   personName 两种都反解出联系人显示名; lineOf 取线 (旧键兜底 weixin)。
  function personName(chatId) {
    let r = String(chatId || "").replace(/^wechat:/, "");
    return r.replace(/^(weixin|wecom):/, "");
  }
  function lineOf(chatId) {
    const r = String(chatId || "").replace(/^wechat:/, "");
    if (r.startsWith("wecom:")) return "wecom";
    if (r.startsWith("weixin:")) return "weixin";
    return "weixin"; // 旧键无段 = 个微
  }
  function chatIdForLine(line, name) { return `wechat:${line}:${name}`; }
  // P1-7: 命中判定按线查 (line 缺省 = 名单页当前线; 事件流按钮传事件归属线)
  function isAutoReplyPerson(name, line) {
    const t = personName(name).toLowerCase();
    return (wlByLine[line || listLine] || []).some((w) => { const k = String(w).trim().toLowerCase(); return k !== "" && t.includes(k); });
  }
  function isBlockedPerson(name, line) {
    const t = personName(name).toLowerCase();
    return (blByLine[line || listLine] || []).some((b) => { const k = String(b).trim().toLowerCase(); return k !== "" && t.includes(k); });
  }
  // 唯一写入口: wantAuto / wantBlock 互斥, 都 false = 回到"没设置"。两份名单一次落盘, 提示一次。
  // P1-7: line = 归属线 (画像 chat_id 取线段; 事件流取事件 target; 都缺省 = 当前页线)。
  //   只写该线名单 → 个微拉黑不再静默企微同名联系人 (旧版全局单份的事故面)。
  async function applyReplyPolicy(chatId, wantAuto, wantBlock, line) {
    const name = personName(chatId);
    if (!name) return;
    const ln = line || lineOf(chatId) || listLine;
    let wl = (wlByLine[ln] || []).slice();
    let bl = (blByLine[ln] || []).slice();
    if (wantAuto) {
      if (!wl.includes(name)) wl.push(name);
      bl = bl.filter((x) => x !== name);              // 互斥: 自动回的人不在黑名单
    } else if (wantBlock) {
      if (!bl.includes(name)) bl.push(name);
      wl = wl.filter((x) => x !== name);              // 互斥: 不回复的人不在白名单
    } else {
      wl = wl.filter((x) => x !== name);
      bl = bl.filter((x) => x !== name);
    }
    try {
      await invoke("wl_save", { list: wl, target: ln });
      await invoke("bl_save", { list: bl, target: ln });
      wlByLine = { ...wlByLine, [ln]: wl };
      blByLine = { ...blByLine, [ln]: bl };
      if (wantAuto) listNote = `已让 AI 自动回复「${name}」(${lineLabel(ln)})，下一条消息起生效`;
      else if (wantBlock) listNote = `已设为不回复「${name}」(${lineLabel(ln)})，AI 将永远不理他的消息`;
      else listNote = `已取消对「${name}」(${lineLabel(ln)})的特殊设置` + (rulesFor(ln).strict_whitelist ? "（严格模式下将不再自动回复）" : "（仍会自动回复）");
      fixedChats = { ...fixedChats, [`${ln}|${name}`]: wantAuto ? "auto" : wantBlock ? "block" : "clear" };
    } catch (e) { listNote = "保存失败: " + errText(e); }
  }

  async function saveNickname() {
    try {
      await invoke("set_my_nickname", { nickname: myNickname.trim() });
      settingNote = "昵称已保存";
      listNote = "昵称已保存, 立即生效"; // 该按钮在名单页(群聊@ tab), settingNote 在这页看不见
    } catch (e) { settingNote = "保存失败: " + errText(e); listNote = "保存失败: " + errText(e); }
  }

  // 9/9 老板拍板: 设置页"服务连接"卡删除, testConnect 一并清理

  // 启动后台静默校准 (老板 17:45+ 拍板: 完全从用户视线移除)
  async function silentCalibrate() {
    try {
      await invoke("calibrate_screen");
      lastCalibOk = true;
      lastCalibAt = Date.now();
      // 后端已 emit SUCCESS 状态, 这里不再额外 emit
    } catch (e) {
      lastCalibOk = false;
      console.error("[calibrate silent] FAIL:", e);
      // 失败不打扰用户, 仅 console log
    }
  }

  // v5.4.4 (老板 8/29 16:48 拍板): 删除 Ctrl+Enter 全局快捷键
  //   无实际用处, 且全局 keydown 会在 bot 输入框打字时误触 run_now (微信被无端激活弹前台)
  //   立即回复只保留按钮入口

  // ── 启动初始化 ──
  //   v5.8.8: 只跑一次 (bootStarted 闸) + 返回清理函数 (注销监听 / 停掉轮询)
  $effect(() => {
    if (bootStarted) return;
    bootStarted = true;
    // v5.9.10 (老板 9/18 "点开始运行, 按钮仍然显示开始运行"): webview 一旦重挂载
    //   (实测 9/18 10:48 发生过一次), Svelte 的 running 会被重置为初始 false, 而后端
    //   监控线程还在跑 → 界面"已停止"/按钮"开始运行", 点下去被后端拒"已在运行" →
    //   怎么点都不动。挂载时向后端对账一次真状态, 是 running 就把界面同步过来。
    // MERGE 阶段3: 挂载对账改走 monitor_lines (双端真状态)。旧 trigger_status 单端判据
    //   在双端并发下失真 (企微在跑=running, 个微却没开 → 个微按钮假亮)。
    syncLines().then(() => {
      if (running && !statusText) { statusKind = "idle"; statusText = "正在等待消息..."; }
    });
    initStatus();
    // 终审 9/22: 启动加载统一 catch — 旧写法裸调, 偶发 IPC 失败 = 人设/资料卡片空白
    //   且 bootStarted 闸保证本次运行不再重试, 客户结论只会是"软件坏了"。失败时留一行可点重试。
    const bootLoads = [];
    const bootLoad = (p, name) => bootLoads.push(p.catch((e) => { console.error("[boot]", name, e); bootLoadFail = true; }));
    bootLoad(loadPersonas(), "personas");
    bootLoad(loadKb(), "kb");
    bootLoad(loadKbPacks(), "kbPacks");   // 行业套包列表 (卡片渲染依据)
    bootLoad(loadSuggestions(), "suggestions");   // A13-2: AI 建议列表
    bootLoad(refreshMedia(), "media");
    bootLoad(loadKbStaleCount(), "stale");   // F2: KB 时效提醒数 (页面加载拉一次, 之后随 refreshKb 同步)
    bootLoad(loadKbConflicts(), "conflicts");    // F4: KB 待裁决冲突 (页面加载拉一次)
    bootLoad(loadWhitelist(), "whitelist");
    bootLoad(loadBlacklist(), "blacklist");
    bootLoad(refreshProfiles(), "profiles");  // v3.1: 加载联系人画像
    // (rules 由 v5.14 专属 $effect 加载, 这里不重复调)
    // v5.7.9 (老板 9/12 "联系人画像好像没有自动出来"): 画像列表此前仅启动加载一次,
    //   AI 运行时生成/刷新后界面永远看不到 → 30s 轮询刷新 (invoke 轻量, 只读内存 map)
    const tProfiles = setInterval(refreshProfiles, 30000);
    startCleanups.push(() => clearInterval(tProfiles));
    refreshStats();
    // 加载我的昵称
    invoke("get_my_nickname").then(n => { myNickname = n || ""; }).catch(() => {});
    // v5.6: 启动读顶置状态 (恢复上次设置)
    invoke("get_always_on_top").then(v => { alwaysOnTop = !!v; }).catch(() => {});
    // 启动后台静默校准 (老板 17:45+ 拍板: 完全从用户视线移除, 不显示按钮/状态)
    silentCalibrate();
    // 老板 8/26 12:59 拍板: 启动查一次套餐激活状态
    refreshLicense();
    // 启动 15s 后对账一次加油包并刷新额度条。
    //   客户付完款立刻关软件/断电时, 支付弹窗的 5s 轮询没机会看到 PAID,
    //   而服务端回调只把订单标 PAID(不入账) → 这张单会被永久漏掉。
    const tPack = setTimeout(() => { if (authed) reconcilePacks(); }, 15000);
    startCleanups.push(() => clearTimeout(tPack));
    // 轮询微信检测 + 统计刷新 + 套餐状态 (60s 一次, 后端有缓存)
    const tWechat = setInterval(async () => {
      await refreshWechat();
      await refreshStats();
      if (authed) refreshLicense();
      // MERGE 阶段3: 双端开关态/挂接态以后端为准回刷 (心跳补挂 pending 线 → 卡片自动转真)
      syncLines();
    }, 5000);
    startCleanups.push(() => clearInterval(tWechat));
    // 老板 8/26 14:48 拍板: 30 秒轮询自动校准 (替换原 5 秒 check_rect_changed→silentCalibrate)
    // 注意: calibrate_now 已对齐 .NET 不再激活微信窗口, 30s 校准仅静默刷新 rect, 不会强制置顶
    const tCalib = setInterval(async () => {
      try {
        const changed = await invoke("check_rect_changed");
        if (changed) {
          await silentCalibrate();
        }
      } catch (e) {
        console.error("[calibrate poll] FAIL:", e);
      }
    }, 30000);
    startCleanups.push(() => clearInterval(tCalib));
    // v5.4.4: Ctrl+Enter 全局快捷键已删 (老板 16:48 拍板: 没有实际用处, 会误触 run_now)

    // 卸载/重挂载时统一注销监听 + 停掉全部轮询 (v5.8.8 审计 P2)
    return () => {
      for (const fn of startCleanups.splice(0)) {
        try { fn(); } catch (_) { /* 清理失败不影响卸载 */ }
      }
    };
  });

  // ===== 定时发送 (sched_*): 到点自动把固定文案发给指定联系人 =====
  // 数据以后端为权威: 进页面重拉 sched_list/sched_contacts/sched_names_get (防页面切换丢状态,
  // replyPace/autoSend 同款教训 — 页面 state 只当渲染缓存, 不当事实源)。
  let schedTasks = $state([]);        // SchedTask[] (sched_list)
  let schedContacts = $state([]);     // 可选目标候选 = 白名单∪定时发送名单∪联系人画像
  let schedNames = $state([]);        // 「定时发送名单」
  let schedNameInput = $state("");
  let schedLoading = $state(false);
  let schedNote = $state("");         // 页面级反馈 (成功/失败都要可见)
  let schedEditorOpen = $state(false);
  let schedForm = $state(null);       // 编辑表单草稿 (见 openSchedNew 的形状)
  let schedFormErr = $state("");      // 表单内联报错 (前端校验 + 后端 reject 的中文串)
  let schedSaving = $state(false);
  let schedTestBusyId = $state("");   // 正在试发的任务 id (试发异步且可能十几秒, 防连点)
  let schedRuns = $state([]);         // 运行记录 (sched_runs)
  let schedRunsLoading = $state(false);
  let schedNow = $state(Date.now() / 1000); // 倒计时基准 (与自动刷新同拍走)
  let schedRunFilter = $state("");    // 运行记录按目标过滤 ("" = 全部)
  const SCHED_WD = ["", "周一", "周二", "周三", "周四", "周五", "周六", "周日"]; // 1..7, 1=周一

  // 第一性原理: 这页只回答三个问题 — 什么时候发? 发没发? 发成没?
  // 所以页面开着就自己刷 (30s = 后端调度扫描同拍), 不逼人手点「刷新」。
  $effect(() => {
    if (page !== "schedule") return;
    loadSchedule();
    loadSchedRuns();
    schedNow = Date.now() / 1000;
    const tm = setInterval(() => {
      schedNow = Date.now() / 1000;
      loadSchedule();
      loadSchedRuns();
    }, 30000);
    return () => clearInterval(tm);
  });

  async function loadSchedule() {
    schedLoading = true;
    try {
      const [tasks, contacts, names] = await Promise.all([
        invoke("sched_list"),
        invoke("sched_contacts"),
        invoke("sched_names_get"),
      ]);
      schedTasks = tasks || [];
      schedContacts = contacts || [];
      schedNames = names || [];
    } catch (e) {
      schedNote = "定时任务加载失败: " + errText(e);
    } finally {
      schedLoading = false;
    }
  }

  async function loadSchedRuns() {
    schedRunsLoading = true;
    try {
      schedRuns = (await invoke("sched_runs", { limit: 50 })) || [];
    } catch (e) {
      console.error("[sched_runs]", e);
    } finally {
      schedRunsLoading = false;
    }
  }

  // epoch 秒 → 本地 "YYYY-MM-DD HH:MM"; 0 = 未排程/从未发过 → "—"
  function fmtSchedTime(sec) {
    if (!sec) return "—";
    const d = new Date(sec * 1000);
    const p = (n) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
  }
  // 运行记录时间: 后端可能给 epoch 秒或 ISO 串, 两种都能显示
  function fmtSchedRunTime(v) {
    if (v == null || v === "") return "—";
    if (typeof v === "number") return fmtSchedTime(v);
    return String(v).replace("T", " ").slice(0, 19);
  }
  // 重复 → 人类可读: "2026-10-01 09:00" / "每天 09:00" / "每周一、周四 09:00"
  function fmtSchedRepeat(t) {
    if (t.kind === "once") return t.at || "—";
    if (t.kind === "daily") return `每天 ${t.hhmm}`;
    if (t.kind === "weekly") {
      const ds = (t.weekdays || []).slice().sort((a, b) => a - b).map((d) => SCHED_WD[d] || d).join("、");
      return `每${ds} ${t.hhmm}`;
    }
    return "—";
  }

  // 倒计时: 用户心智是「还要等多久发」, 绝对时间要心算 → 主位给倒计时, 绝对时间垫后。
  //   依赖 schedNow (30s 一跳), 停用/已完成不显示倒计时。
  function fmtSchedCountdown(t) {
    if (!t.enabled) return t.kind === "once" && !t.missed ? "已完成·不再发" : "已停用";
    if (!t.next_fire_at) return "未排程";
    const diff = t.next_fire_at - schedNow;
    if (diff <= 0) return "即将发送…";
    const m = Math.floor(diff / 60);
    if (m < 1) return "不到 1 分钟后";
    if (m < 60) return `${m} 分钟后`;
    const h = Math.floor(m / 60);
    if (h < 24) return `${h} 小时 ${m % 60} 分后`;
    return `${Math.floor(h / 24)} 天后`;
  }
  // 轮换确定性: 下次要发的是第几条 (后端 rotation_text = texts[fire_count % len])
  function schedNextTextIdx(t) {
    const n = (t.texts || []).length;
    if (n <= 1) return -1;
    return ((t.fire_count || 0) % n + n) % n;
  }
  // 单次任务快捷时间 (自测场景: 1 分钟后看一眼真机链路与否)
  function schedQuickAt(mins) {
    const f = schedForm;
    if (!f) return;
    const d = new Date(Date.now() + mins * 60000);
    const p = (n) => String(n).padStart(2, "0");
    f.atLocal = `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
  }
  // 空状态一键自测已撤 (老板 9/28 拍板): 验证链路走任务卡「试发」按钮即可,
  //   文件传输助手不该在用户任务页当一等公民。
  // 运行记录过滤: 任务失败时按目标名对账, 不用在 50 行里肉眼扫
  const schedRunsFiltered = $derived(
    !schedRunFilter ? schedRuns : schedRuns.filter((r) => (r.chat_title || "") === schedRunFilter)
  );
  const schedRunTargets = $derived([
    ...new Set(schedTasks.flatMap((t) => t.targets || []).concat(schedRuns.map((r) => r.chat_title).filter(Boolean))),
  ]);

  function openSchedNew() {
    // 默认「每天 09:00」: 定时发送最高频场景是每日问候/催办, 单次反而要额外选日期
    schedForm = {
      id: "", name: "", targets: [], targetInput: "",
      textsArr: [""], kind: "daily", atLocal: "", hhmm: "09:00", weekdays: [],
      enabled: true,
    };
    schedFormErr = "";
    schedEditorOpen = true;
  }
  function openSchedEdit(t) {
    schedForm = {
      id: t.id, name: t.name, targets: [...(t.targets || [])], targetInput: "",
      textsArr: (t.texts && t.texts.length) ? [...t.texts] : [""],
      kind: t.kind,
      atLocal: t.kind === "once" ? String(t.at || "").replace(" ", "T") : "",
      hhmm: t.kind !== "once" ? (t.hhmm || "09:00") : "",
      weekdays: t.kind === "weekly" ? [...(t.weekdays || [])] : [],
      enabled: !!t.enabled,
      fire_count: t.fire_count || 0, // 编辑弹窗给「下次要发的那条」打标记
    };
    schedFormErr = "";
    schedEditorOpen = true;
  }
  function closeSchedEditor() {
    schedEditorOpen = false;
    schedForm = null;
    schedFormErr = "";
  }

  function toggleSchedTarget(name) {
    const f = schedForm;
    if (!f) return;
    f.targets = f.targets.includes(name) ? f.targets.filter((x) => x !== name) : [...f.targets, name];
  }
  function addSchedTarget() {
    const f = schedForm;
    if (!f) return;
    const name = f.targetInput.trim();
    if (!name) return;
    if (!f.targets.includes(name)) f.targets = [...f.targets, name];
    f.targetInput = "";
  }
  function addSchedText() {
    const f = schedForm;
    if (!f) return;
    f.textsArr = [...f.textsArr, ""];
  }
  function removeSchedText(i) {
    const f = schedForm;
    if (!f) return;
    // 至少保留 1 条
    f.textsArr = f.textsArr.length <= 1 ? [""] : f.textsArr.filter((_, idx) => idx !== i);
  }
  function toggleSchedWeekday(d) {
    const f = schedForm;
    if (!f) return;
    f.weekdays = f.weekdays.includes(d) ? f.weekdays.filter((x) => x !== d) : [...f.weekdays, d];
  }

  async function saveSched() {
    const f = schedForm;
    if (!f || schedSaving) return;
    const name = f.name.trim();
    if (!name) { schedFormErr = "请填写任务名称"; return; }
    const targets = f.targets.map((s) => String(s).trim()).filter(Boolean);
    if (targets.length === 0) { schedFormErr = "请至少选择或输入一个发送目标"; return; }
    const texts = f.textsArr.map((s) => String(s).trim()).filter(Boolean);
    if (texts.length === 0) { schedFormErr = "请至少填写一条发送内容"; return; }
    let at = "", hhmm = "", weekdays = [];
    if (f.kind === "once") {
      if (!f.atLocal) { schedFormErr = "请选择发送时间"; return; }
      at = String(f.atLocal).replace("T", " "); // datetime-local "YYYY-MM-DDTHH:MM" → "YYYY-MM-DD HH:MM"
      if (!/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$/.test(at)) { schedFormErr = "发送时间格式不正确，请重新选择"; return; }
    } else {
      if (!f.hhmm) { schedFormErr = "请选择发送时间"; return; }
      hhmm = f.hhmm;
      if (f.kind === "weekly") {
        weekdays = [...f.weekdays].sort((a, b) => a - b);
        if (weekdays.length === 0) { schedFormErr = "请至少勾选一个星期"; return; }
      }
    }
    schedSaving = true;
    schedFormErr = "";
    // 手输的新名字先并入「定时发送名单」再保存任务 — 后端校验目标须在候选名单内
    // (候选 = 白名单∪定时发送名单∪联系人画像), 名单先落库才不会被当"不在候选"打回
    const newNames = targets.filter((n) => !schedNames.includes(n));
    if (newNames.length > 0) {
      const next = [...schedNames, ...newNames];
      try {
        await invoke("sched_names_save", { names: next });
        schedNames = next;
      } catch (e) {
        console.error("[sched_names_save]", e); // 名单写失败不拦任务保存, 后端校验兜底报人话
      }
    }
    try {
      const saved = await invoke("sched_save", {
        task: {
          id: f.id, name, targets, texts, kind: f.kind, at, hhmm, weekdays,
          enabled: f.enabled !== false,
          next_fire_at: 0, last_fired_at: 0, last_ok: false, last_reason: "", missed: false, created_at: 0,
        },
      });
      // 保存后用返回值刷新列表 (后端回填了 next_fire_at)
      const idx = schedTasks.findIndex((t) => t.id === saved.id);
      if (idx >= 0) schedTasks[idx] = saved;
      else schedTasks = [saved, ...schedTasks];
      closeSchedEditor();
      schedNote = f.id ? "任务已保存" : "任务已创建";
    } catch (e) {
      schedFormErr = errText(e); // 后端校验失败 reject 的中文串, 原样给用户
    } finally {
      schedSaving = false;
    }
  }

  async function deleteSched(t) {
    if (!confirm(`确定删除定时任务「${t.name}」吗？\n\n删除后不可恢复。`)) return;
    try {
      await invoke("sched_delete", { id: t.id });
      schedTasks = schedTasks.filter((x) => x.id !== t.id);
      schedNote = "已删除";
    } catch (e) {
      schedNote = "删除失败: " + errText(e);
    }
  }

  async function toggleSched(t) {
    try {
      const updated = await invoke("sched_toggle", { id: t.id, enabled: !t.enabled });
      const idx = schedTasks.findIndex((x) => x.id === t.id);
      if (idx >= 0) schedTasks[idx] = updated;
      schedNote = updated.enabled ? `已启用「${t.name}」` : `已停用「${t.name}」`;
    } catch (e) {
      schedNote = "操作失败: " + errText(e);
    }
  }

  // 试发 = 把该任务的文案试发到「文件传输助手」, 异步可能十几秒 → 按钮 loading 态防连点
  async function testSched(t) {
    if (schedTestBusyId) return;
    schedTestBusyId = t.id;
    schedNote = "";
    try {
      const msg = await invoke("sched_test_send", { texts: t.texts });
      schedNote = String(msg || "") || "试发完成（已发到「文件传输助手」，请查收）";
    } catch (e) {
      schedNote = "试发失败: " + errText(e);
    } finally {
      schedTestBusyId = "";
    }
  }

  // 「定时发送名单」chip 增删, 改完立即落盘 (与白名单同款交互)
  async function addSchedName() {
    const name = schedNameInput.trim();
    if (!name || schedNames.includes(name)) { schedNameInput = ""; return; }
    const next = [...schedNames, name];
    try {
      await invoke("sched_names_save", { names: next });
      schedNames = next;
      schedNameInput = "";
    } catch (e) {
      schedNote = "名单保存失败: " + errText(e);
    }
  }
  async function removeSchedName(idx) {
    const next = schedNames.filter((_, i) => i !== idx);
    try {
      await invoke("sched_names_save", { names: next });
      schedNames = next;
    } catch (e) {
      schedNote = "名单保存失败: " + errText(e);
    }
  }
</script>

<main class="manager-root">
  <!-- 2026-12-04 老板令: 人工接待软件内小弹窗 — 新联系人进待人工时浮出,
       文案「个微·张三 需要人工接待」, 12s 自动收起; 名单常驻待办红条 (不丢) -->
  {#if manualToast}
    <div class="manual-toast" role="alert">
      <div class="manual-toast-title">⚠ {lineLabel(manualToast.line) || "微信"}·{manualToast.name} 需要人工接待</div>
      <div class="manual-toast-body">{manualToast.preview || "(客户消息预览不可用)"}</div>
      <div class="manual-toast-btns">
        <label class="manual-voice-sw" title="人工接待语音播报 (个微/企微各一句话提醒)">
          <input type="checkbox" checked={voiceOn} onchange={(e) => setVoicePref(e.target.checked)} /> 语音
        </label>
        <button class="btn btn-sm" onclick={() => { manualToast = null; }}>知道了</button>
        <button class="btn btn-sm btn-primary" onclick={() => resumeManual(manualToast.line, manualToast.name)}>AI 继续接待</button>
      </div>
    </div>
  {/if}
  <!-- 2026-12-04 老板令: 恢复托管总结对话框 — 总结/复制 AI 不在场期间的对话,
       注入上下文让 AI 接着聊; 可点「忽略」直接恢复 -->
  {#if resumeDialog}
    <div class="resume-overlay" onclick={(e) => { if (e.target === e.currentTarget) resumeDialog = null; }}>
      <div class="resume-card">
        <div class="resume-title">恢复 AI 接管 · {lineLabel(resumeDialog.line) || "微信"}·{resumeDialog.name}</div>
        <div class="resume-hint">AI 让位期间不知道你们聊了什么。简单总结您刚说了什么（或把对话复制进去），AI 就能接着聊不留空档。</div>
        {#if resumeDialog.holds.length > 0}
          <div class="resume-holds">
            <div class="resume-holds-title">AI 让位期间的客户消息（可参考复制）：</div>
            {#each resumeDialog.holds as h}
              <div class="resume-hold-item">· {h}</div>
            {/each}
          </div>
        {/if}
        <textarea class="resume-note" bind:value={resumeDialog.note} rows="3"
          placeholder="例：我答应给他减 50，明天发货；他说要先问问家人"></textarea>
        <div class="resume-btns">
          <button class="btn" onclick={() => finishResume(null)}>忽略</button>
          <button class="btn btn-primary" onclick={() => finishResume(resumeDialog.note)}>提交并恢复</button>
        </div>
      </div>
    </div>
  {/if}
  {#if !authed}
    <div class="auth-overlay">
      <div class="auth-card">
        <div class="auth-logo">
          <Icon name="logo" size={28} />
          <h1>微客AI助手</h1>
        </div>
        <p class="auth-sub">微信消息智能回复 · 一键开启自动客服</p>

        {#if authView === "login"}
          <h2 class="auth-title">登录</h2>
          <div class="auth-field">
            <label>手机号</label>
            <input type="tel" placeholder="请输入手机号" bind:value={authPhoneInput} maxlength="11" />
          </div>
          <div class="auth-field">
            <label>密码</label>
            <input type="password" placeholder="请输入密码" bind:value={authPwdInput} />
          </div>
          <!-- 老板 8/26 16:46+ 拍板: 记住账号密码 (去"30天"文字, 对勾左对齐输入框) -->
          <label class="auth-remember">
            <input type="checkbox" bind:checked={rememberLogin} />
            <span>记住账号和密码</span>
          </label>
          {#if rememberDaysLeft > 0}
            <div class="auth-note subtle">当前已记住, 还剩 {rememberDaysLeft} 天</div>
          {/if}
          {#if authErr}<div class="auth-err">{authErr}</div>{/if}
          {#if authNote}<div class="auth-note">{authNote}</div>{/if}
          <button class="auth-btn primary" disabled={authBusy} onclick={doLogin}>
            {authBusy ? "登录中..." : "登 录"}
          </button>
          <div class="auth-forgot">
            <a onclick={() => { authView = "forgot"; authErr = ""; authNote = ""; authPwdInput = ""; authPwdInput2 = ""; authSmsCode = ""; }}>忘记密码?</a>
          </div>
          <div class="auth-switch">
            还没有账号? <a onclick={() => { authView = "register"; authErr = ""; authNote = ""; }}>立即注册</a>
          </div>

        {:else if authView === "register"}
          <h2 class="auth-title">注册账号</h2>
          <div class="auth-field">
            <label>手机号</label>
            <input type="tel" placeholder="请输入手机号" bind:value={authPhoneInput} maxlength="11" />
          </div>
          <div class="auth-field sms">
            <label>验证码</label>
            <div class="sms-row">
              <input type="text" placeholder="6 位验证码" bind:value={authSmsCode} maxlength="6" />
              <button class="sms-btn" disabled={authBusy || smsCooldown > 0} onclick={() => sendSmsCode("register")}>
                {smsCooldown > 0 ? `${smsCooldown}秒后重发` : "获取验证码"}
              </button>
            </div>
          </div>
          <div class="auth-field">
            <label>密码 (至少 6 位, 含字母数字)</label>
            <input type="password" placeholder="请设置密码" bind:value={authPwdInput} />
          </div>
          <!-- v5.14 (老板 8/31 16:56+ 拍板): 注册表单加推荐码输入框 -->
          <div class="auth-field">
            <label>推荐码 (选填, 填上你和朋友各得 500 条回复额度)</label>
            <input type="text" placeholder="朋友的推荐码, 留空跳过" bind:value={authReferralCode} maxlength="32" />
          </div>
          <!-- 老板 8/26 16:46+ 拍板: 记住账号密码 (去"30天") -->
          <label class="auth-remember">
            <input type="checkbox" bind:checked={rememberLogin} />
            <span>注册后记住账号和密码</span>
          </label>
          <!-- A23(老板 9/3 拍板): 注册协议勾选 (PIPL 告知-同意) -->
          <label class="auth-remember">
            <input type="checkbox" bind:checked={agreeTerms} />
            <span>我已阅读并同意
              <a class="legal-link" onclick={() => legalDlg = "user"}>《用户协议》</a>和
              <a class="legal-link" onclick={() => legalDlg = "privacy"}>《隐私政策》</a>
            </span>
          </label>
          {#if authErr}<div class="auth-err">{authErr}</div>{/if}
          {#if authNote}<div class="auth-note">{authNote}</div>{/if}
          <button class="auth-btn primary" disabled={authBusy} onclick={doRegister}>
            {authBusy ? "注册中..." : "注 册"}
          </button>
          <div class="auth-switch">
            已有账号? <a onclick={() => { authView = "login"; authErr = ""; authNote = ""; }}>直接登录</a>
          </div>

        {:else if authView === "forgot"}
          <!-- 重置密码视图 -->
          <h2 class="auth-title">重置密码</h2>
          <div class="auth-field">
            <label>手机号</label>
            <input type="tel" placeholder="请输入手机号" bind:value={authPhoneInput} maxlength="11" />
          </div>
          <div class="auth-field sms">
            <label>验证码</label>
            <div class="sms-row">
              <input type="text" placeholder="6 位验证码" bind:value={authSmsCode} maxlength="6" />
              <button class="sms-btn" disabled={authBusy || smsCooldown > 0} onclick={() => sendSmsCode("forgot")}>
                {smsCooldown > 0 ? `${smsCooldown}秒后重发` : "获取验证码"}
              </button>
            </div>
          </div>
          <div class="auth-field">
            <label>新密码 (至少 6 位, 含字母数字)</label>
            <input type="password" placeholder="请输入新密码" bind:value={authPwdInput} />
          </div>
          <div class="auth-field">
            <label>确认新密码</label>
            <input type="password" placeholder="请再次输入新密码" bind:value={authPwdInput2} />
          </div>
          {#if authErr}<div class="auth-err">{authErr}</div>{/if}
          {#if authNote}<div class="auth-note">{authNote}</div>{/if}
          <button class="auth-btn primary" disabled={authBusy} onclick={doResetPassword}>
            {authBusy ? "重置中..." : "重置密码"}
          </button>
          <div class="auth-switch">
            想起密码了? <a onclick={() => { authView = "login"; authErr = ""; authNote = ""; authPwdInput = ""; authPwdInput2 = ""; authSmsCode = ""; }}>返回登录</a>
          </div>
        {/if}

        <div class="auth-footer">
          微客 AI 助手 © 2026 · 云端账号 · 联网即用
        </div>
      </div>
    </div>
  {/if}

  <!-- 批 A v4: 套餐购买弹窗 -->
  {#if showQrDialog && orderResult}
    <div class="qr-overlay" onclick={closeQrDialog}>
      <div class="qr-card" onclick={(e) => e.stopPropagation()}>
        <h2>扫码支付</h2>
        <p class="qr-plan">套餐: {qrOrderedPlan().label}</p>
        <!-- M3: 实付金额 = 订单报价 (抵扣/补差后); 无报价回退本单牌价 -->
        <!-- 弹窗的套餐与金额一律取本单 (服务端 create-order 回传的 plan), 不能用 selectedPlan 兜底:
             加油包(pack*) 下单不会改 selectedPlan, 旧码会把加油包价显示成当前高亮档位的价 (如 ¥880) -->
        {#if orderResult?.quote && orderResult.quote.credit > 0}
          <p class="qr-price">金额: ¥{orderResult.pay_amount ?? orderResult.quote.pay} <s class="qr-list-strike">¥{qrOrderedPlan().price}</s> ({orderResult.quote.action === "buyup" ? "已付抵本金" : "剩余价值抵扣"} ¥{orderResult.quote.credit})</p>
        {:else}
          <p class="qr-price">金额: ¥{orderResult?.pay_amount ?? orderResult?.quote?.pay ?? qrOrderedPlan().price}</p>
        {/if}
        {#if orderResult.url_qrcode && !qrStale}
          <img class="qr-img" src={orderResult.url_qrcode} alt="支付二维码" onerror={() => (qrStale = true)} />
        {:else if qrStale}
          <div class="qr-img qr-expired">
            <p>二维码已过期</p>
            <button class="auth-btn" disabled={payBusy} onclick={() => buyPlan(orderResult?.plan?.id || selectedPlan)}>
              重新生成二维码
            </button>
          </div>
        {/if}
        <p class="qr-tip">请用微信扫描二维码完成支付, 支付成功后套餐自动激活</p>
        <p class="qr-tip subtle">订单号: {orderResult.trade_no}</p>
        <p class="qr-tip status-line" class:paid={payOrderStatus === "PAID"} class:active={payOrderStatus === "ACTIVATED"}>
          订单状态: {payStatusCn(payOrderStatus)} (每 5 秒自动刷新{qrStale ? ", 二维码过期后降为 30 秒" : ""})
        </p>
        {#if payForcing}
          <p class="qr-tip subtle">正在强制刷新激活状态...</p>
        {/if}
        <button class="auth-btn secondary" disabled={payForcing} onclick={forceCheckPaid}>
          我已付款, 强制刷新激活
        </button>
        <button class="auth-btn" onclick={closeQrDialog}>关闭</button>
      </div>
    </div>
  {/if}

  <!-- ═══ v5.5b 主管理界面 (单窗口, 老板 8/31 10:00 拍板: 不做前后台分离, 与微泡划清界限) ═══ -->
  <!-- 顶栏: V LOGO + 名称 + 运行状态 -->
  <header class="topbar" class:collapsed={sideCollapsed}>
    <!-- v5.7: 侧栏折叠按钮 (老板 11:23 拍板: 需要时可折叠消失) -->
    <button class="top-fold" onclick={toggleSide} title={sideCollapsed ? "展开侧栏" : "折叠侧栏"}>
      {#if sideCollapsed}
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18M3 12h18M3 18h18"/></svg>
      {:else}
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 17l-5-5 5-5M18 17l-5-5 5-5"/></svg>
      {/if}
    </button>
    <div class="brand">
      <!-- v5.41+ (老板 9/3 17:43+ 拍板): 删除顶栏重复的 logo 图标, 因为左上角已有同样的产品 logo (跟 [≡] 菜单旁的 logo 同名), 现在 .brand 容器只保留 "运行总览" 按钮 -->
      <!-- v5.15 (老板 8/31 17:33+ 拍板): "运行总览" 按钮从侧栏移到这里, 替代原 "微客AI助手" 字样 -->
      <button
        class="brand-home"
        class:active={page === "home"}
        onclick={() => page = "home"}
        title="回主页 (运行状态 · 实时事件 · 联系人画像)"
      >
        <Icon name="home" size={17} />
        <span>主页</span>
      </button>
    </div>
    <div class="top-status">
      <!-- 12-02 (老板令「这3行合并为1行」): 原首页 status-banner + master-bar 两行并入顶栏 ——
           状态点/文案 = 原横幅语义 (bannerText/bannerKind), 额度 chip 与总开关同排。
           侧栏折叠 (窗口 520) 时 .top-status-text/.quota-chip 自动隐藏, 只剩点+开关。 -->
      <span class="status-dot kind-{bannerKind}"></span>
      <span class="top-status-text" title={bannerText}>{bannerText}</span>
      <!-- 12-03 (老板令「太挤了, 能合并的全合并」): 原独立 quota-chip 与账号徽章语义重叠
           (畅享版·剩X条 vs 账号·已激活 都在讲套餐状态), 合并进右侧账号胶囊, 顶栏少一格。 -->
      <!-- 12-02 总开关 (老板令「顶部加一个总开关, 可以同时控制两个」): 一键起停双端监控。
           任一线在跑 → "全部暂停"; 两条都停 → "全部开始" (企微未解锁则只起个微并提示)。 -->
      <button class="master-toggle" class:on={(running && !lineUi.wxH) || (wcOn && !lineUi.wcH)} onclick={toggleAll} disabled={allBusy || wcBusy}
              title={(running && !lineUi.wxH) || (wcOn && !lineUi.wcH) ? "点一下, 同时暂停个人微信与企业微信两条线的监控" : "点一下, 同时开始个人微信与企业微信监控"}>
        <span class="master-label">{lineUi.wxH ? "企微监控" : lineUi.wcH ? "个微监控" : running && wcOn ? "双端监控" : running ? "个微监控" : wcOn ? "企微监控" : "双端监控"}</span>
        <span class="master-action">{(running && !lineUi.wxH) || (wcOn && !lineUi.wcH) ? "全部暂停" : "全部开始"}</span>
      </button>
      <!-- v5.6 (老板 8/31 拍板 A): 运行时窗口顶置 (always_on_top), 防止被微信遮住 -->
      <button
        class="top-pin"
        class:on={alwaysOnTop}
        title={alwaysOnTop ? "窗口已顶置 (点击取消)" : "点击顶置窗口 (运行时不被微信遮)"}
        onclick={toggleAlwaysOnTop}
      >
        <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5"/><path d="M9 10.76V5a3 3 0 0 1 6 0v5.76a2 2 0 0 0 .59 1.41l2.83 2.83A2 2 0 0 1 17 17H7a2 2 0 0 1-1.41-3l2.83-2.83A2 2 0 0 0 9 10.76Z"/></svg>
        顶置
      </button>
    </div>
    <!-- 老板 8/28 16:25+ 拍板: 主页永远不显示未激活横幅, 状态只在账号按钮显示 -->
    <!-- 12-03 (老板令「太挤了, 能合并的全合并」): 账号胶囊吸收原 quota-chip —— 一格同时显示
         套餐档位 + 剩余条数 + 激活状态, 点开额度详情弹窗 (含重置时间/加油包); 账号管理页仍在
         左侧栏「账号」入口。未激活时转琥珀提示续费。 -->
    {#if authed}
      <div class="account-badge">
        <button
          class="badge-account-btn"
          class:badge-active={licenseActive}
          class:badge-inactive={!licenseActive}
          onclick={openQuotaDetail}
          title={licenseActive ? (trialSoon ? `套餐${trialSoonText}, 点击查看额度/续费` : "点击查看额度详情") : "账号未激活, 点击查看"}
          class:badge-soon={trialSoon}
        >
          <span class="badge-status-dot"></span>
          <span class="badge-status-text">
            {#if trialSoon}已激活 · {trialSoonText}
            {:else if quota}{quota.tier} · 剩 {quota.month_cap ? quota.month_left : "∞"} 条
            {:else}{licenseActive ? "已激活" : "未激活"}{/if}
          </span>
        </button>
        <button class="badge-logout" onclick={doLogout} title="退出登录">×</button>
      </div>
    {/if}
  </header>

  <!-- 12-03 顶栏合并 (老板令「能合并的全合并」): 额度详情弹窗从首页分支整体上移到顶层 ——
       顶栏账号胶囊现在在任意页面点开都是它, 遮罩也才能盖住整窗。 -->
  {#if quotaDetailOpen}
    <div class="quota-panel-mask" onclick={() => (quotaDetailOpen = false)}>
      <div class="quota-panel" onclick={(e) => e.stopPropagation()}>
        <div class="quota-panel-head">
          <span>额度详情</span>
          <button class="quota-panel-close" onclick={() => (quotaDetailOpen = false)}>×</button>
        </div>

        <div class="quota-cloud">
          <!-- v5.8.16: 这句话原来写"按激活日 7 天循环" —— 云端账本根本没有周期循环概念
               (服务端只有"月池 + 日池", 见 quota.js peek)。12-02 周额度取消后,
               本机门禁也只剩"按月一个池", 两边口径彻底一致。 -->
          <div class="quota-cloud-tag">云端账本 · 实时权威 · 按月统计</div>
          {#if quotaDetailLoading && !quotaDetail}
            <div class="quota-panel-hint">云端查询中…</div>
          {:else if quotaDetailErr}
            <div class="quota-panel-hint quota-panel-err" title={quotaDetailErr}>
              {quotaErrText(quotaDetailErr)}
              <button class="quota-retry" onclick={openQuotaDetail}>重试</button>
            </div>
          {:else if quotaDetail?.success}
            <div class="quota-cloud-tier">{quotaDetail.tier}{String(quotaDetail.plan || "").includes("yearly") ? " · 年付" : ""}{quotaDetail.active ? "" : " · 未激活"}</div>
            <!-- v5.8.18 (老板 9/14 "到期需要强制停止AI回复"): 到期不是"额度少一点", 是**已经停了**。
                 只显示 0/500 会让店主以为还能用 —— 必须把结论直接写出来, 并给续费入口。 -->
            {#if quotaDetail.license_state === "inactive"}
              <div class="quota-panel-hint quota-panel-err">
                套餐已到期，自动回复已停止；续费后立即自动恢复（无需重装或重启软件）
              </div>
            {/if}
            <!-- 云端账本是"月池 + 日池", 没有周池字段; 旧码读 week_used/weekly 恒空 → 每周都显示 "0 / 不限" -->
            <div class="quota-row"><span>本月 AI 回复</span><b>{quotaDetail.month_used || 0} / {quotaDetail.monthly == null ? "不限" : quotaDetail.monthly} 条</b></div>
            <!-- v5.8.18 (老板 9/14 "加油包改为用完为止"): 加油包现在是**跨月累计、用到完为止**
                 的余额, 客户必须看得见还剩多少 —— 否则"付了钱看不见"就是投诉源头。 -->
            {#if quotaDetail.bonus_left > 0}
              <div class="quota-row">
                <span>加油包剩余</span>
                <b>{quotaDetail.bonus_left} 条<small class="quota-cap-hint">不随月度刷新, 用完为止</small></b>
              </div>
            {/if}
            {#if quotaDetail.monthly != null}
              <div class="quota-bar"><i style={'width:' + quotaPct(quotaDetail.month_used || 0, quotaDetail.monthly) + '%'}></i></div>
            {/if}
            {#if quotaDetail.daily != null}
              <div class="quota-row"><span>今日</span><b>{quotaDetail.day_used} / {quotaDetail.daily} 条</b></div>
            {/if}
            <!-- v5.8.17: 刷新时刻由服务端算 (month_reset_ts) —— 账期以**购买日**为锚
                 (8/26 买 → 每月 26 号刷新), 客户端不再假设计算。month_anchored 为真时
                 明确标出"按购买日", 免得客户以为还是每月 1 号。 -->
            {#if quotaDetail.month_reset_ts}
              <div class="quota-row">
                <span>月额度刷新{quotaDetail.month_anchored ? "（按购买日）" : ""}</span>
                <b>{fmtResetAt(quotaDetail.month_reset_ts)}<small class="quota-cap-hint">{fmtResetIn(quotaDetail.month_reset_ts)}</small></b>
              </div>
            {/if}
          {/if}
        </div>

        {#if quota}
          <div class="quota-local">
            <!-- 12-02 (老板令「周额度取消」): 原"本机门禁 · 周额度每 7 天滚动刷新"整块
                 作废 —— 月卡额度一次性全额可用, 本机与云端同为"按月一个池"。
                 这里只保留与额度联动的功能说明 (学习消耗), 数字以上方云端账本为准。 -->
            <div class="quota-cloud-tag">本机说明</div>
            <!-- v5.9.2 (老板 9/17 拍板): 学习额度并入消息额度后, 不再有独立的学习字数/图片上限。
                 这里只说明"学一份资料消耗几条", 客户自己能从上面的"剩余条数"算出还能学几份。 -->
            <div class="quota-row"><span>资料学习消耗</span><b>每份 {quota.learn_cost ?? 5} 条消息</b></div>
          </div>
        {/if}

        <div class="quota-panel-foot">额度用完即停止自动回复，买加油包或升级后立即恢复
          <a href="#plans" onclick={(e) => { e.preventDefault(); page = "plans"; quotaDetailOpen = false; }}>升级套餐</a>
          <!-- 12-03 顶栏合并: 账号胶囊改开本弹窗后, 原「点账号进账号页」的路径在这里补回 -->
          <a href="#account" onclick={(e) => { e.preventDefault(); page = "account"; loadReferral(); quotaDetailOpen = false; }}>账号管理</a>
        </div>
      </div>
    </div>
  {/if}

  <!-- 终审 9/22: 启动数据加载失败 → 一行可点重试 (旧版失败静默, 列表空白一整天) -->
  {#if bootLoadFail && authed}
    <div class="note" style="margin: 0 12px 8px; color:#c0392b; cursor:pointer;" onclick={retryBootLoads} role="button" tabindex="0" onkeydown={(e) => e.key === "Enter" && retryBootLoads()}>
      ⚠ 部分数据加载失败，请点这里重试
    </div>
  {/if}

  <!-- 老板 8/28 16:25+ 拍板: 主页彻底去掉未激活横幅 (状态只在账号内显示 + 说明) -->
  <!-- 旧代码已删除:
  {#if authed && !licenseActive && !inLicenseGrace()}
    <div class="license-banner">...</div>
  {/if}
  -->

  <!-- v5.5 管理界面布局: 左侧栏 + 内容区 (替代旧 bottom-nav) -->
  <div class="mgr-body" class:collapsed={sideCollapsed}>
    <nav class="side-nav">
      <!-- v5.15 (老板 8/31 17:33+ 拍板): 运行总览按钮移到了顶栏 (替代原"微客AI助手"字样) -->
      <!-- A18+合并(老板 9/3 拍板): 人设页整体并入资料页; 套包人设不单独展示, 启用套包=话术+人设一体切换 -->
      <!-- v5.8.15 (老板 9/14 令 "用户找不到返回首页"): 侧栏首位补主页入口, 与顶栏"主页"按钮双入口 -->
      <button class:active={page === "home"} onclick={() => page = "home"}><Icon name="home" size={17} />主页</button>
      <!-- v5.6.0 (9/6 老板拍板): 资料 = 知识库/学习资料/发送素材 三 tab 合页; 黑名单并入"名单"页第三 tab "群聊@" -->
      <button class:active={page === "kb"} onclick={() => page = "kb"}><Icon name="book" size={17} />资料</button>
      <button class:active={page === "rules"} onclick={() => page = "rules"}><Icon name="shield" size={17} />规则</button>
      <button class:active={page === "settings"} onclick={() => { page = "settings"; loadVoiceMaterial().catch(() => {}); }}><Icon name="gear" size={17} />设置</button>
      <!-- v5.18 (老板 8/31 18:35+ 拍板): 联系人菜单项 (后台手动维护联系人画像) -->
      <button class:active={page === "contacts"} onclick={() => page = "contacts"}><Icon name="persona" size={17} />联系人</button>
      <!-- 定时发送: 到点自动把固定文案发给指定联系人 (单次/每天/每周), 复用 send 图标 -->
      <button class:active={page === "schedule"} onclick={() => page = "schedule"}><Icon name="send" size={17} />定时发送</button>
      <div class="side-nav-sep"></div>
      <button class="side-nav-minor" class:active={page === "whitelist"} onclick={() => page = "whitelist"}><Icon name="shield" size={15} />名单</button>
      <button class="side-nav-minor" class:active={page === "account"} onclick={() => { page = "account"; loadReferral(); }}><Icon name="persona" size={15} />账号</button>
      {#if !account?.active}
        <button class="side-nav-minor side-nav-highlight" class:active={page === "plans"} onclick={() => page = "plans"}><Icon name="cart" size={15} />购买套餐</button>
      {/if}
    </nav>
    <div class="mgr-content">


  {#if page === "home"}
    <!-- v5.3.3 老板 16:46+ 拍板 A: 实时事件流为主区 (对标 .NET 8/23 WinForms 主列表) -->
    <section class="home">
      <!-- 12-02 (老板令「这3行合并为1行」): 原"状态横幅"与"总开关"两行已并入顶栏
           (.top-status), 首页从双端控制卡开始; 红色警示条 (winTooSmall) 仍在原位最上方。 -->

      <!-- v5.9.2 (老板 9/17): 微信窗口太小 → 常驻红色警示条。
           12-02 三合一后状态横幅并入顶栏, 本条仍是首页正文第一行常显: 窗口太小时后端整轮中止,
           bannerText 仍可能是 "正在等待消息中" (假活), 只有这条能明确告诉用户"现在真的没在工作"。 -->
      {#if winTooSmallActive}
        <div class="todo-list">
          <div class="todo-banner red" style="cursor:pointer;" onclick={() => { winTooSmallPopup = true; }}>
            <span>⚠ <b>微信窗口太小，暂时无法自动回复。</b>把微信窗口拉大到 800×600 以上（能看到左侧联系人列表）即可自动恢复，不用重启。</span>
            <button class="btn btn-sm" onclick={(e) => { e.stopPropagation(); winTooSmallPopup = true; }}>怎么改</button>
          </div>
        </div>
      {/if}

      <!-- v5.9.7 (老板 9/17 客户实报"用户安装了, TSF 输入法有问题"): 拟人输入未启用 → 常驻提示 + 一键启用。
           为什么必须常显: 引擎没启用时回复要么走"粘贴方式"(弱), 要么通道异常直接发不出去 ——
           客户只会觉得"这软件不回消息", 却不知道点一下就能修好。
           v5.9.36 (老板 9/26 拍板"自己会修就不要横幅"): 只剩"未授权求启用"一种形态;
           "已授权但未装载"的横幅整支删除 — 自愈链会修, 不用客户动手。 -->
      {#if imeBannerOn}
        <div class="todo-list">
          <div class="todo-banner">
            <span>⚙ <b>建议启用「拟人输入」引擎：</b>打字会像真人一样一个字一个字敲进微信，降低被判定为机器人操作的风险。{imeBannerMsg}</span>
            <button class="btn btn-sm btn-primary" disabled={imeBusy} onclick={quickEnableIme}>{imeBusy ? "启用中…" : "一键启用"}</button>
            <button class="btn btn-sm" onclick={snoozeImeBanner}>暂不</button>
          </div>
        </div>
      {/if}
      {#if replyMode === "draft"}
        <div class="todo-list">
          <div class="todo-banner">
            <span>✍ <b>当前为「人工草稿」模式：</b>AI 回复会打进当前微信输入框，等你过目后按回车才会发出（资料/语音仍自动发）。</span>
            <button class="btn btn-sm" onclick={() => { page = "settings"; }}>切换模式</button>
          </div>
        </div>
      {/if}
      {#if todoList.length > 0}
        <div class="todo-list">
          {#each todoList as t}
            <div class="todo-banner" class:red={t.level === "red"}>
              <span>{t.text}</span>
              {#each (t.btns || []) as b}
                <button class="btn btn-sm" class:btn-primary={b.primary} onclick={() => todoAction(b.act)}>{b.label}</button>
              {/each}
            </div>
          {/each}
        </div>
      {/if}

      <!-- v5.9.37 (老板拍板 3): 词库同步进度 — 轻量一行, 同步中显示进度, 完成后 4s 收掉。
           同步在后台线程, 回复不受影响; 文案强调"不影响使用", 把等待从"像卡死"变"看得见"。 -->
      {#if kbSync && !kbSyncJustDone}
        <div class="todo-list">
          <div class="todo-banner">
            <span>⏳ <b>词库智能同步中…</b> {kbSync.done}/{kbSync.total} 条（自动进行, 不影响自动回复，可正常使用软件）</span>
          </div>
        </div>
      {:else if kbSyncJustDone}
        <div class="todo-list">
          <div class="todo-banner">
            <span>✓ <b>词库已就绪</b>（{kbSync ? kbSync.done : 0}/{kbSync ? kbSync.total : 0} 条）</span>
          </div>
        </div>
      {/if}

      <!-- v5.8.11: 空名单 + 严格模式 = 一个都不回 (静默失效) —— 这条常驻, 不可忽略
           P1-7: 双线拆档后按"两线都空"才告警 (个微严格模式但名单在企微档 = 不误报)
           P2-12: 严格模式也按线判 —— 任一线开着严格且两线名单全空 = 会静默 -->
      {#if (rulesFor("weixin").strict_whitelist || rulesFor("wecom").strict_whitelist) && onboardState().wlEmptyBoth}
        <div class="onboard-warn">
          <span><b>⚠ 现在不会有任何回复：</b>AI 只回"自动回复"名单里的人，但名单还是空的，所有客户都会被跳过。</span>
            <button class="onboard-link" onclick={() => (page = "whitelist")}>去加人 →</button>
        </div>
      {/if}

      <!-- v5.8.11: 首启三步引导 (三步都完成 / 点"不再提示"后消失) -->
      {#if !onboardHidden && !onboardState().done}
        <div class="onboard-card">
          <div class="onboard-head">
            <span>三步就能开始用</span>
            <button class="onboard-x" onclick={hideOnboard} title="不再提示">✕</button>
          </div>
          <div class="onboard-steps">
            <button class="onboard-step" class:done={onboardState().wlOk} onclick={() => (page = "whitelist")}>
              <i>{onboardState().wlOk ? "✓" : "1"}</i>
              <span><b>加谁回谁不回</b><em>没设置的人不回；最省事的加法是到「联系人」页, 给要回复的人点亮「自动回」</em></span>
            </button>
            <button class="onboard-step" class:done={onboardState().personaOk} onclick={() => (page = "kb")}>
              <i>{onboardState().personaOk ? "✓" : "2"}</i>
              <span><b>选行业方案 / 人设</b><em>一句话换好话术和语气；没有合适行业就用通用基础方案</em></span>
            </button>
            <button class="onboard-step" class:done={onboardState().kbOk} onclick={() => (page = "kb")}>
              <i>{onboardState().kbOk ? "✓" : "3"}</i>
              <span><b>传资料（可以跳过）</b><em>价目表 / 手册 / 客服 FAQ 传上去就会学，报价按原文答</em></span>
            </button>
          </div>
          <div class="onboard-foot">
            <span>不确定怎么弄？左侧「设置」页里有逐步图文说明。</span>
            <!-- 老板 9/22 令"做好引导, 包括让用户看帮助内容": 首启卡直达完整帮助 -->
            <button class="onboard-link" onclick={() => (showHelp = true)}>看完整帮助 →</button>
          </div>
        </div>
      {/if}

      <!-- 主操作 — v5.9.30 小白化定稿 + MERGE-20261130 阶段3 (老板 11-30 形态令):
           双端独立监控开关, 无切换下拉; 两线并发监控, 回复串行执行。
           12-03 (老板令「太挤了, 能合并的全合并」): 原两张大卡压成一张双行卡 ——
           每行 = 名称 + 状态 + 启停 + 立即回复, 信息一条不减, 首屏少一整块高度。 -->
      <div class="lines-card">
        {#if !lineUi.wxH}
        {#if lineUi.wxC}
        <!-- 折叠窄条 (老板 12-07 令): 只留名称+状态, 一键展开回全行 -->
        <div class="line-row line-row-fold" class:line-row-on={running}>
          <span class="line-name">个人微信</span>
          <span class="line-card-badge" class:ok={running && wxAttached} class:pend={running && !wxAttached}>
            <span class="line-card-dot"></span>
            {running ? (wxAttached ? "监控中" : "等窗口打开") : "未监控"}
          </span>
          <span class="line-row-spacer"></span>
          <button class="btn btn-ghost btn-sm line-ui-btn" onclick={() => foldLine("wxC")} title="展开这一行">展开</button>
        </div>
        {:else}
        <div class="line-row" class:line-row-on={running}>
          <span class="line-name">个人微信</span>
          <span class="line-card-badge" class:ok={running && wxAttached} class:pend={running && !wxAttached}>
            <span class="line-card-dot"></span>
            {running ? (wxAttached ? "监控中" : "等窗口打开") : "未监控"}
          </span>
          <span class="line-row-spacer"></span>
          {#if running}
            <button class="btn btn-cta-danger btn-sm" onclick={stopBot} title="点一下, 立刻停止读微信消息和回复, 随时可以再开始">先歇会儿</button>
          {:else}
            <button class="btn btn-cta-primary btn-sm" onclick={startBot} title="点一下, 开始盯着微信, 名单里的人来消息就自动回">开始接消息</button>
          {/if}
          <button class="btn btn-secondary btn-sm" onclick={() => runNow("weixin")} disabled={runNowCooldown.weixin > 0} title="强制触发一次个人微信回复">
            {runNowCooldown.weixin > 0 ? `冷却 ${runNowCooldown.weixin}s` : '立即回复'}
          </button>
          <button class="btn btn-ghost btn-sm line-ui-btn" onclick={() => foldLine("wxC")} title="把这一行折成窄条, 省出屏幕">收起</button>
          <button class="btn btn-ghost btn-sm line-ui-btn" onclick={() => hideLine("wx")} title="隐藏这一行 (卡片下方可随时「显示」恢复; 隐藏后总开关不再启动它)">隐藏</button>
        </div>
        {/if}
        {/if}
        {#if !lineUi.wcH}
        {#if lineUi.wcC}
        <!-- 折叠窄条: 企微行含升级闸态徽标 (68 版"专业版可用"不因折叠丢失) -->
        <div class="line-row line-row-fold" class:line-row-on={wcOn} class:line-row-locked={wecomLocked && !wcOn}>
          <span class="line-name">企业微信</span>
          <span class="line-card-badge" class:ok={wcOn && wcAttached} class:pend={wcOn && !wcAttached}>
            <span class="line-card-dot"></span>
            {wcOn ? (wcAttached ? "监控中" : "等窗口打开") : (wecomLocked ? "专业版可用" : "未监控")}
          </span>
          <span class="line-row-spacer"></span>
          <button class="btn btn-ghost btn-sm line-ui-btn" onclick={() => foldLine("wcC")} title="展开这一行">展开</button>
        </div>
        {:else}
        <div class="line-row" class:line-row-on={wcOn} class:line-row-locked={wecomLocked && !wcOn}>
          <span class="line-name">企业微信</span>
          <span class="line-card-badge" class:ok={wcOn && wcAttached} class:pend={wcOn && !wcAttached}>
            <span class="line-card-dot"></span>
            {wcOn ? (wcAttached ? "监控中" : "等窗口打开") : (wecomLocked ? "专业版可用" : "未监控")}
          </span>
          <span class="line-row-spacer"></span>
          {#if wcOn}
            <button class="btn btn-cta-danger btn-sm" onclick={stopWecom} disabled={wcBusy} title="点一下, 立刻停止读企业微信消息和回复, 随时可以再开始">先歇会儿</button>
          {:else}
            <button class="btn btn-cta-primary btn-sm" onclick={startWecom} disabled={wcBusy} title={wecomLocked ? "企业微信自动回复需升级专业版 / 畅享版" : "点一下, 开始盯着企业微信, 名单里的人来消息就自动回"}>
              {wecomLocked ? "升级解锁" : "开始接消息"}
            </button>
          {/if}
          <button class="btn btn-secondary btn-sm" onclick={() => runNow("wecom")} disabled={runNowCooldown.wecom > 0 || wecomLocked} title={wecomLocked ? "企业微信自动回复需专业版 / 畅享版" : "强制触发一次企业微信回复"}>
            {runNowCooldown.wecom > 0 ? `冷却 ${runNowCooldown.wecom}s` : '立即回复'}
          </button>
          <button class="btn btn-ghost btn-sm line-ui-btn" onclick={() => foldLine("wcC")} title="把这一行折成窄条, 省出屏幕">收起</button>
          <button class="btn btn-ghost btn-sm line-ui-btn" onclick={() => hideLine("wc")} title="隐藏这一行 (卡片下方可随时「显示」恢复; 隐藏后总开关不再启动它)">隐藏</button>
        </div>
        {/if}
        {/if}
        {#if lineUi.wxH}
        <!-- 隐藏恢复条 (老板 12-07 拍板「隐藏线不参与启动」): 恢复后默认以折叠窄条出现 -->
        <div class="lines-restore"><span>个人微信 已隐藏</span><button class="btn btn-ghost btn-sm line-ui-btn" onclick={() => showLine("wx")}>显示</button></div>
        {/if}
        {#if lineUi.wcH}
        <div class="lines-restore"><span>企业微信 已隐藏</span><button class="btn btn-ghost btn-sm line-ui-btn" onclick={() => showLine("wc")}>显示</button></div>
        {/if}
      </div>

      <!-- 老板 9/10 定稿: 3 卡商家语言; 12-02 老板令: 中间卡撤下"秒答占比"(黑盒不暴露
           知识库匹配方式), 改"今日挡下" (名单外/群聊/重复自动不答, 不扣额度) -->
      <div class="today-cards">
        <div class="tcard">
          <div class="tcard-num">{stats.today.replies || 0}</div>
          <div class="tcard-label">今日回复</div>
          <div class="tcard-sub">每回复 1 条扣 1 条额度</div>
        </div>
        <!-- 12-02 (老板令): 撤下「秒答占比」—— 回复走知识库还是 AI 属内部黑盒,
             客户只按条扣额度, 不该看到匹配方式占比。换成「今日挡下」(名单外/群聊/
             重复等按规则自动不答的条数, 与额度口径自洽: 挡下的不扣额)。 -->
        <div class="tcard">
          <div class="tcard-num">{(stats.today.dedup_skips || 0) + (stats.today.blacklist_skips || 0) + (stats.today.group_skips || 0) + (stats.today.dead_loops || 0)}</div>
          <div class="tcard-label">今日挡下</div>
          <div class="tcard-sub">名单外 / 群聊 / 重复消息自动不答</div>
        </div>
        <div class="tcard">
          <div class="tcard-num">{avgLatencyText}<span class="tcard-unit">{avgLatencyUnit}</span></div>
          <div class="tcard-label">平均速度</div>
          <div class="tcard-sub">AI 生成一条回复用时</div>
        </div>
      </div>

      <!-- 11/29 (老板令·极简版): 消息处理记录 = 当天每轮一张卡 —
           过程结果 (已回复/跳过/失败+原因) 和 AI 问答在同一张卡里, 可直接改答/存知识库 -->
      <div class="flow flow-main">
        <div class="row" style="justify-content: space-between; align-items: center; margin-bottom: 6px;">
          <div class="section-title" style="margin: 0;">消息处理记录</div>
          <span class="hint" style="margin: 0;">当天 · 上下滚动回看</span>
        </div>
        {#if feedNote}<div class="hint" style="margin: 0 0 6px;">{feedNote}</div>{/if}
        {#if feedLog.length > 0}
          <div class="feed-bar">
            <span>今天 {feedStats.total} 条 · 已回复 {feedStats.replied} · 跳过 {feedStats.skipped} · 失败 {feedStats.failed}{#if feedPendingCount > 0} · 待确认 {feedPendingCount}{/if}</span>
            {#if feedPendingCount > 0}
              <span class="feed-bar-actions">
                <button class="btn btn-sm" onclick={() => { feedOnlyPending = !feedOnlyPending; }}>{feedOnlyPending ? "看全部" : `只看待确认 (${feedPendingCount})`}</button>
                <button class="btn btn-sm" onclick={runFeedSummary} disabled={feedSummaryBusy} title="调用一次 AI, 把当天置信度低的回答归纳成可入库的知识条目建议 (不会自动写库)">{feedSummaryBusy ? "归纳中…" : "AI 总结"}</button>
              </span>
            {/if}
          </div>
        {/if}
        {#if feedSummary}
          <div class="feed-summary">
            <div class="feed-summary-h">
              <span>AI 汇总 · 建议入库的知识条目</span>
              <button class="btn btn-sm" onclick={() => feedCopy(feedSummary)}>复制</button>
              <button class="btn btn-sm" onclick={() => { feedSummary = ""; }}>收起</button>
            </div>
            <div class="feed-summary-body">{feedSummary}</div>
            <div class="hint" style="margin: 6px 0 0;">只是建议, 没写进知识库 — 要生效请在各条卡片上点「修改 → 保存并存入知识库」</div>
          </div>
        {/if}
        {#if feedLog.length === 0}
          <div class="empty">{feedLoading ? "读取中…" : "今天还没有处理记录 — 收到消息后, 每一轮的处理结果和 AI 回答会显示在这里, 回答可随时修改并存入知识库"}</div>
        {:else}
          {#each feedVisible as e, i (feedKey(e, i))}
            <div class="feed-card" class:feed-card-slim={!e.a}>
              <div class="feed-meta">
                <span class="feed-src" class:feed-src-wecom={e.target === "wecom"}>{e.target === "wecom" ? "企微" : "个微"}</span>
                <span class="feed-chat">{e.chat || "未知会话"}</span>
                <span class="feed-time">{feedClock(e.created_at)}</span>
                <span class="feed-tag" class:feed-tag-ok={e.outcome === "ok" || e.outcome === "scheduled_ok"} class:feed-tag-skip={e.outcome === "skipped"} class:feed-tag-bad={e.outcome === "failed" || e.outcome === "scheduled_failed"}>{feedOutcomeLabel(e)}</span>
                {#if e.a}<span class="feed-tag">{feedSourceLabel(e.source)}</span>{/if}
                {#if e.edited}<span class="feed-tag feed-tag-edited">已修改</span>{/if}
                {#if feedConfTier(e)}<span class="feed-conf" title={feedConfHint(e)}>置信度 {feedConfTier(e)}</span>{/if}
              </div>
              {#if e.q}
                <div class="feed-q"><b>客户:</b> {e.q}</div>
              {:else if e.preview}
                <div class="feed-q"><b>消息:</b> {e.preview}</div>
              {/if}
              {#if e.a}
                {#if feedEditingKey === feedKey(e, i)}
                  <textarea class="input" style="width: 100%; min-height: 72px; font-size: 13px; line-height: 1.5;" bind:value={feedDraft} disabled={feedBusyKey === feedKey(e, i)}></textarea>
                  <div class="row" style="gap: 6px; margin-top: 6px; flex-wrap: wrap;">
                    <button class="btn btn-primary btn-sm" onclick={() => saveFeedEditAndKb(e, feedKey(e, i))} disabled={feedBusyKey === feedKey(e, i)}>保存并存入知识库</button>
                    <button class="btn btn-sm" onclick={() => saveFeedEdit(e, feedKey(e, i))} disabled={feedBusyKey === feedKey(e, i)}>仅保存修改</button>
                    <button class="btn btn-sm" onclick={() => { feedEditingKey = ""; }}>取消</button>
                  </div>
                {:else}
                  <div class="feed-a"><b>AI:</b> {e.a}</div>
                  <div class="row feed-acts" style="gap: 6px; margin-top: 6px; flex-wrap: wrap;">
                    <button class="btn btn-sm" onclick={() => feedCopy(e.a)}>复制</button>
                    <button class="btn btn-sm" onclick={() => startFeedEdit(e, feedKey(e, i))}>修改</button>
                    <button class="btn btn-primary btn-sm" onclick={() => saveFeedKb(e, feedKey(e, i), e.a)} disabled={feedBusyKey === feedKey(e, i)}>存入知识库</button>
                  </div>
                {/if}
              {:else}
                {#if e.reason}<div class="feed-reason">{e.reason}</div>{/if}
                {#if e.chat && feedSkipKind(e)}
                  {@const fcKey = `${e.target || "weixin"}|${e.chat}`}
                  {#if fixedChats[fcKey]}
                    <div class="flow-fix"><span class="flow-fix-ok">✓ {fixedChats[fcKey] === "auto" ? "已设为自动回复，他下一条消息起 AI 就回" : fixedChats[fcKey] === "block" ? "已设为不回复他" : "已恢复默认设置"}</span></div>
                  {:else if feedSkipKind(e) === "white"}
                    <div class="flow-fix">
                      <span class="flow-fix-hint">想让 AI 以后自动回「{e.chat}」({lineLabel(e.target || "weixin")})？</span>
                      <button class="btn btn-sm btn-primary" onclick={() => applyReplyPolicy(e.chat, true, false, e.target || "weixin")}>让它自动回</button>
                      <button class="btn btn-sm" onclick={() => applyReplyPolicy(e.chat, false, true, e.target || "weixin")}>不回复它</button>
                    </div>
                  {:else}
                    <div class="flow-fix">
                      <span class="flow-fix-hint">「{e.chat}」被设为不回复 ({lineLabel(e.target || "weixin")})</span>
                      <button class="btn btn-sm" onclick={() => applyReplyPolicy(e.chat, true, false, e.target || "weixin")}>恢复自动回</button>
                      <button class="btn btn-sm" onclick={() => applyReplyPolicy(e.chat, false, false, e.target || "weixin")}>解除设置</button>
                    </div>
                  {/if}
                {/if}
              {/if}
            </div>
          {/each}
        {/if}
      </div>

      <!-- 跳过细分 (有数据时才显示) -->
      {#if (stats.today.blacklist_skips || 0) + (stats.today.group_skips || 0) + (stats.today.dead_loops || 0) + (stats.today.dedup_skips || 0) > 0}
        <div class="skip-stats">
          跳过: 不回复的 {stats.today.blacklist_skips || 0} · 群里没@ {stats.today.group_skips || 0} · 死循环 {stats.today.dead_loops || 0} · 防抖 {stats.today.dedup_skips || 0}
        </div>
      {/if}

      <!-- v3.1 联系人会话画像 — 老板 9/10: 空态别占一大块, 有数据才出卡 -->
      {#if profiles.length > 0}
        <div class="flow flow-profile">
          <div class="section-title">联系人画像 <span class="profile-count">({profiles.length})</span></div>
          {#each profiles.slice(0, 8) as p (p.chat_id)}
            <div class="profile-row" onclick={() => { profileEditing = p.chat_id; profileUserInput = p.user_profile || ""; profileAiInput = p.ai_profile || ""; profileNote = ""; }}>
              <div class="profile-info">
                <span class="profile-name">{p.display_name || personName(p.chat_id)}</span>
                <span class="profile-count-tag">{p.message_count} 轮</span>
              </div>
              <div class="profile-preview">
                {#if p.ai_profile}
                  {p.ai_profile.slice(0, 50)}{p.ai_profile.length > 50 ? '...' : ''}
                {:else}
                  <span class="hint">暂无 AI 画像</span>
                {/if}
              </div>
              {#if p.user_profile}
                <div class="profile-supplement">📝 {p.user_profile.slice(0, 30)}{p.user_profile.length > 30 ? '...' : ''}</div>
              {/if}
            </div>
          {/each}
        </div>
      {:else}
        <div class="home-hintline">联系人画像在「联系人」页维护: 可手写, 也可点「生成草稿」让 AI 根据最近聊天起草 (不会自动改动)</div>
      {/if}
    </section>

  {:else if page === "contacts"}
    <!-- v5.18 (老板 8/31 18:35+ 拍板): 联系人菜单项 - 客户可手动维护联系人画像
         支持手动添加新联系人 (无需聊天触发), 编辑身份/爱好/职业等基本信息, 删除联系人 -->
    <section class="contacts-section">
      <div class="section-title">联系人画像</div>
      <p class="hint">手动维护联系人基本信息 (身份 / 爱好 / 职业 / 备注)。AI 画像可手写或点「生成草稿」起草, 只有保存才生效。</p>

      <!-- 添加联系人按钮 -->
      <div style="margin-bottom: 12px;">
        {#if !contactCreating}
          <button class="btn btn-secondary btn-sm" onclick={() => { contactCreating = true; contactNewId = ""; contactNewLine = "weixin"; contactNewProfile = ""; }}>
            + 添加联系人
          </button>
        {:else}
          <div class="card" style="padding: 12px;">
            <div class="card-title" style="font-size: 13px; margin-bottom: 8px;">新建联系人</div>
            <div style="display: flex; align-items: center; gap: 8px; margin-bottom: 8px;">
              <span class="hint" style="white-space: nowrap;">归属线</span>
              <select
                bind:value={contactNewLine}
                style="padding: 6px 8px; border: 1px solid var(--border); border-radius: 4px;"
              >
                <option value="weixin">个微</option>
                <option value="wecom">企微</option>
              </select>
            </div>
            <input
              type="text"
              bind:value={contactNewId}
              placeholder="联系人名称 (需与聊天窗口标题一致, 例如: 李女士 / 张老板)"
              style="width: 100%; padding: 6px 8px; margin-bottom: 8px; border: 1px solid var(--border); border-radius: 4px;"
            />
            <textarea
              bind:value={contactNewProfile}
              placeholder="基本信息 (身份 / 爱好 / 职业 / 备注)&#10;例如: 工程师, 35岁, 喜欢户外运动, 已复购3次"
              rows="3"
              style="width: 100%; padding: 6px 8px; margin-bottom: 8px; border: 1px solid var(--border); border-radius: 4px; resize: vertical; font-family: var(--font);"
            ></textarea>
            <div style="display: flex; gap: 6px;">
              <button class="btn btn-primary btn-sm" onclick={saveNewContact}>保存</button>
              <button class="btn btn-secondary btn-sm" onclick={() => { contactCreating = false; }}>取消</button>
            </div>
          </div>
        {/if}
      </div>

      {#if contactNote}
        <div class="note" style="margin-bottom: 12px;">{contactNote}</div>
      {/if}

      <!-- 联系人列表 -->
      {#if profiles.length === 0}
        <div class="empty" style="padding: 24px; text-align: center; color: var(--text-hint);">
          暂无联系人。点击上方"+ 添加联系人"手动创建。
        </div>
      {:else}
        <div class="card-grid">
          {#each profiles as p (p.chat_id)}
            {@const pLine = lineOf(p.chat_id)}
            <div class="card">
              <div class="card-icon"><Icon name="persona" size={20} /></div>
              <div class="card-title">{p.display_name || personName(p.chat_id)} <span class="profile-count-tag">{lineLabel(pLine)}</span></div>
              <div class="card-desc">
                {#if p.ai_profile}
                  AI: {p.ai_profile.slice(0, 60)}{p.ai_profile.length > 60 ? '...' : ''}
                {:else}
                  <span class="hint">暂无 AI 画像</span>
                {/if}
              </div>
              {#if p.user_profile}
                <div class="card-desc" style="color: var(--accent); font-size: 12px;">
                  老板补充: {p.user_profile.slice(0, 40)}{p.user_profile.length > 40 ? '...' : ''}
                </div>
              {/if}
              <div class="card-meta">{p.message_count || 0} 轮</div>
              <!-- v5.9.30 (老板拍板): 回复策略双胶囊 — 按钮写结果不写机制, 点一下即定, 再点取消 -->
              <div class="reply-strategy">
                <button
                  class="rs-pill {isAutoReplyPerson(p.chat_id, pLine) ? "rs-on" : ""}"
                  title={isAutoReplyPerson(p.chat_id, pLine)
                    ? "开着 — 他一发消息, AI 就替他回。再点一下取消"
                    : "点一下: 让 AI 以后自动回复他 (下一条消息起生效)"}
                  onclick={(e) => { e.stopPropagation(); applyReplyPolicy(p.chat_id, !isAutoReplyPerson(p.chat_id, pLine), false, pLine); }}
                >自动回</button>
                <button
                  class="rs-pill {isBlockedPerson(p.chat_id, pLine) ? "rs-block" : ""}"
                  title={isBlockedPerson(p.chat_id, pLine)
                    ? "屏蔽中 — 他的消息 AI 永远不理。再点一下解除"
                    : "点一下: 从此不回复他 (同行 / 骚扰号)"}
                  onclick={(e) => { e.stopPropagation(); applyReplyPolicy(p.chat_id, false, !isBlockedPerson(p.chat_id, pLine), pLine); }}
                >不回复</button>
                {#if !isAutoReplyPerson(p.chat_id, pLine) && !isBlockedPerson(p.chat_id, pLine)}
                  <span class="rs-none">{rulesFor(pLine).strict_whitelist ? "没设置 · AI 不回" : "没设置 · AI 会回"}</span>
                {/if}
              </div>
              <div style="display: flex; gap: 4px; margin-top: 6px;">
                <button class="btn btn-secondary btn-sm" onclick={() => editContact(p)}>编辑</button>
                <button class="btn btn-danger btn-sm" onclick={() => deleteContact(p.chat_id)}>删除</button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>

  {:else if page === "rules"}
    <!-- v5.3.3 老板 17:41 拍板: 规则系统 - 关键词/严格白名单/时段 三块 -->
    <section class="rules-section">
      <div class="section-title">规则</div>
      <p class="hint">自定义触发/回复规则，覆盖默认行为</p>
      <!-- P2-12 (12-04 双线拆档): 关键词/时段/严格模式按线独立落盘 rules.json / rules_wecom.json -->
      <div class="row" style="margin-bottom: 8px; gap: 6px; align-items: center;">
        <span class="hint">这些规则管哪端:</span>
        <button class="btn btn-sm" class:btn-primary={rulesLine === "weixin"} onclick={() => (rulesLine = "weixin")}>个微</button>
        <button class="btn btn-sm" class:btn-primary={rulesLine === "wecom"} onclick={() => (rulesLine = "wecom")}>企微</button>
      </div>
      {#if rulesNote}<div class="note" style="margin: 0 0 8px; color:#c0392b;">⚠ {rulesNote}</div>{/if}

      <!-- 规则 1: 关键词触发 -->
      <div class="rule-card">
        <div class="rule-card-head">
          <span class="rule-card-icon"><Icon name="book" size={18} /></span>
          <span class="rule-card-title">关键词触发</span>
          <label class="rule-switch">
            <input type="checkbox" bind:checked={rules.keyword.enabled} onchange={saveRules} />
            <span class="rule-switch-slider"></span>
          </label>
        </div>
        <p class="rule-card-desc">当客户消息包含指定关键词时，自动用配置的回复回复（优先级最高，匹配即返回）</p>
        {#if rules.keyword.enabled}
          <div class="rule-list">
            {#each rules.keyword.entries as entry, idx (idx)}
              <div class="rule-list-item">
                <span class="rule-list-key">「{entry.kw}」</span>
                <span class="rule-list-arrow">→</span>
                <span class="rule-list-val">{entry.reply}</span>
                <button class="rule-del" onclick={() => removeKeyword(idx)} title="删除">×</button>
              </div>
            {/each}
          </div>
          <div class="rule-add">
            <input class="rule-input" placeholder="关键词 (如: 价格)" bind:value={newKw} />
            <input class="rule-input" placeholder="自动回复 (如: 您好, 详情看 https://...)" bind:value={newReply} />
            <button class="btn btn-secondary rule-add-btn" onclick={addKeyword} disabled={!newKw.trim() || !newReply.trim()}>添加</button>
          </div>
        {/if}
      </div>

      <!-- 规则 2: 时段规则 (v5.6.0: 严格白名单已搬到 whitelist 页面顶部) -->
      <div class="rule-card">
        <div class="rule-card-head">
          <span class="rule-card-icon"><Icon name="folder" size={18} /></span>
          <span class="rule-card-title">工作时段</span>
          <label class="rule-switch">
            <input type="checkbox" bind:checked={rules.time_window.enabled} onchange={saveRules} />
            <span class="rule-switch-slider"></span>
          </label>
        </div>
        <p class="rule-card-desc">仅在指定时段自动回复，其他时段静默 (避免深夜打扰)</p>
        {#if rules.time_window.enabled}
          <div class="rule-time-row">
            <span class="rule-time-label">开始</span>
            <input class="rule-input rule-input-time" type="time" bind:value={rules.time_window.start} onchange={saveRules} />
            <span class="rule-time-label">结束</span>
            <input class="rule-input rule-input-time" type="time" bind:value={rules.time_window.end} onchange={saveRules} />
          </div>
        {/if}
      </div>

      <!-- 规则 4: 回复节奏 (12-04 老板令: 人为延迟全砍 + 拆条做成开关, UI 注明计费不变) -->
      <div class="rule-card">
        <div class="rule-card-head">
          <span class="rule-card-icon"><Icon name="gear" size={18} /></span>
          <span class="rule-card-title">回复节奏</span>
        </div>
        <p class="rule-card-desc">回复全速发出，不再人为等待（原"按真人打字速度停顿几秒"已去除）</p>
        <div class="setting-row">
          <div>
            <span>拟人拆条</span><br/>
            <span class="hint">
              {#if splitBubbles}
                开启中 · 25~200 字的回复拆成 2~3 条气泡连发，更像真人打字
              {:else}
                关闭中 · 一句回复一条气泡直达（最快）
              {/if}
            </span>
          </div>
          <button class="toggle {splitBubbles ? 'on' : ''}" onclick={() => setSplitBubbles(!splitBubbles)}>
            {splitBubbles ? "开" : "关"}
          </button>
        </div>
        <p class="rule-card-desc" style="margin-top:8px; color:#27ae60;">
          计费不受影响：拆条只是把同一条回复分多条发出，回答 1 个问题，只扣 1 条。
        </p>
      </div>

      <!-- 表情包回复卡片: 老板 9/10 拍板删除该功能 (上传的是 1x1 占位图 + 落在学习库禁发) → UI 一并撤掉 -->

      <!-- 位置卡片自动发送(收藏定位): 9/11 老板拍板整功能移除 (坐标点击类, 增加出错概率) -->

      <!-- 老板 9/8 拍板: 快递查询自动回复 — 专业版/畅享版专属 (后端 express_query 门禁已内置) -->
      <div class="rule-card">
        <div class="rule-card-head">
          <span class="rule-card-icon"><Icon name="cart" size={18} /></span>
          <span class="rule-card-title">快递查询自动回复</span>
          <span class="pro-badge">PRO</span>
        </div>
        <p class="rule-card-desc">客户发来快递运单号时，自动查物流轨迹并回复最新物流状态，无需手动查询。专业版 / 畅享版可用</p>
        {#if planAllowsProFeature()}
          <p class="rule-card-desc" style="font-size:12px; color:var(--text-2);">当前账号已开通，客户发运单号即自动生效，无需设置</p>
        {:else}
          <button class="btn btn-secondary btn-sm" onclick={() => requirePro("快递查询")}>升级解锁</button>
        {/if}
      </div>

      <!-- A43 砍价让利授权: v5.39.2 老板 9/11 拍板整体删除 — 让利/报价话术用户在知识库自行配置, 不再要独立按钮 -->
    </section>

  {:else if page === "account"}
<!-- 老板 8/27 17:14+ 拍板: 账号页 (账号/有效期/推荐码/剩余时长/套餐/推荐人数/奖励时长) -->
    <section>
      <div class="section-title">账号</div>
      <div class="account-detail">
        <div class="account-row"><span class="account-label">手机账号</span><span>{authPhone || (account?.phone ?? "—")}</span></div>
        <div class="account-row"><span class="account-label">支付套餐</span><span>{account ? planDisplayName(account.plan) : "—"}</span></div>
        <div class="account-row"><span class="account-label">套餐状态</span><span class:ok-text={account?.active}>{account?.active ? "已激活" : "未激活"}</span></div>
        <div class="account-row"><span class="account-label">有效期至</span><span>{fmtExpiry(account?.expires_at)}</span></div>
        <div class="account-row"><span class="account-label">剩余时长</span><span>{fmtDaysLeft(account?.days_left)}</span></div>
      </div>
      <div class="row">
        <button class="btn btn-primary" onclick={() => { const cur = String(account?.plan || ""); selectedPlan = ["std_monthly","std_yearly","pro_monthly","pro_yearly","unl_monthly","unl_yearly"].includes(cur) ? cur : "pro_yearly"; page = "plans"; }}>购买 / 续费套餐</button>
        <button class="btn btn-secondary" onclick={refreshLicense}>刷新状态</button>
      </div>

      <!-- 推荐有礼: 注册成功双方各得 500 条回复额度, 有效期 1 个月 (12-01 老板令) -->
      <div class="rule-card" style="margin-top: 12px;">
        <div class="rule-card-head">
          <span class="rule-card-icon"><Icon name="persona" size={18} /></span>
          <span class="rule-card-title">推荐有礼</span>
        </div>
        <p class="rule-card-desc">把推荐码分享给朋友, TA 注册成功你俩<b>各得 500 条</b>回复额度（有效期 1 个月）。</p>
        <div class="account-row"><span class="account-label">我的推荐码</span><span class="mono">{refData?.ref_code ?? "—"}</span></div>
        <div class="row" style="margin-top: 8px;">
          <button class="btn btn-secondary btn-sm" onclick={copyRefLink}>复制推荐链接</button>
        </div>
        {#if !bindDone}
          <div class="row" style="margin-top: 8px;">
            <input type="text" placeholder="有朋友的推荐码? 填这里" bind:value={bindCodeInput} maxlength="32" style="max-width: 220px;" />
            <button class="btn btn-secondary btn-sm" onclick={bindReferral} disabled={bindBusy}>
              {bindBusy ? "绑定中..." : "绑定推荐码"}
            </button>
          </div>
          <p class="hint" style="margin: 4px 0 0;">只在第一次付费前有效; 绑过或已付费后会提示绑不了</p>
        {/if}
        {#if refNote}
          <p class="hint" style="margin: 8px 0 0;">{refNote}</p>
        {/if}
      </div>

      <!-- 激活码兑换 (上市批 9/18): 渠道卡/客服补偿卡 -->
      <div class="rule-card" style="margin-top: 12px;">
        <div class="rule-card-head">
          <span class="rule-card-icon"><Icon name="cart" size={18} /></span>
          <span class="rule-card-title">激活码兑换</span>
        </div>
        <p class="rule-card-desc">从客服或渠道拿到激活码? 在这里兑换开通套餐。</p>
        <div class="row">
          <input type="text" placeholder="例如: 2A3B-4C5D-6E7F-8G9H" bind:value={redeemInput} maxlength="32" style="max-width: 260px;" class="mono" />
          <button class="btn btn-primary" onclick={redeemActivation} disabled={redeemBusy || !redeemInput.trim()}>
            {redeemBusy ? "兑换中..." : "立即兑换"}
          </button>
        </div>
        {#if redeemOkMsg}
          <p class="hint" style="margin: 8px 0 0; color: var(--ok, #2e9e5b);">{redeemOkMsg}</p>
        {/if}
        {#if redeemNote}
          <p class="hint" style="margin: 8px 0 0;">{redeemNote}</p>
        {/if}
      </div>

      <!-- F1: 会话导出 (history_export_csv → 路径; open_exports_dir → 打开目录) -->
      <div class="rule-card" style="margin-top: 12px;">
        <div class="rule-card-head">
          <span class="rule-card-icon"><Icon name="folder" size={18} /></span>
          <span class="rule-card-title">导出对话记录</span>
        </div>
        <p class="rule-card-desc">把 AI 与客户的对话历史导出为 CSV 表格文件，方便自己留档或分析</p>
        <div class="row" style="margin-bottom: 0;">
          <button class="btn btn-secondary" onclick={exportHistory} disabled={exportBusy}>
            {exportBusy ? "导出中..." : "导出对话记录"}
          </button>
          {#if exportPath}
            <button class="btn btn-sm" onclick={openExportsDir}>打开文件夹</button>
          {/if}
        </div>
        {#if exportPath}
          <p class="hint" style="margin: 8px 0 0; word-break: break-all;">已导出到: {exportPath}</p>
        {/if}
        {#if exportNote}
          <p class="hint" style="margin: 8px 0 0;">{exportNote}</p>
        {/if}
      </div>

      <!-- 老板 8/28 16:25+ 拍板: 账号页加未激活说明 (主页不放横幅, 详情只在这里看) -->
      <!-- v5.6.0 (老板 9/6 拍板): 已激活文案改写, 强调云端 AI (文字图片都能看懂) + 走图片理解 -->
      {#if !licenseActive}
        <div class="account-status-card account-status-inactive">
          <div class="account-status-title">当前为「未激活」状态</div>
          <p class="account-status-desc">
            自动回复使用<strong>预设模板（兜底回复）</strong>，不是 AI 智能回复。
            激活套餐后, 自动回复将启用云端 AI (文字图片都能看懂) — 文本消息由云端 AI 实时思考回复, 客户发图片也会自动识别图片内容并回复。
          </p>
          <p class="account-status-desc">
            <strong>什么是兜底回复？</strong><br/>
            • 命中本地知识库（资料）时, 直接发送资料里的预设答案<br/>
            • 未命中知识库时, 发送通用友好话术（如"您好, 客服稍后回复"）<br/>
            • 不使用云端AI, 完全本地运行, 不消耗云端额度
          </p>
          <p class="account-status-desc">
            <strong>激活后</strong>：每条消息都由云端 AI (文字图片都能看懂) 实时生成回复, 支持文字、图片理解、多轮上下文、个性化人设、行业知识库匹配。
          </p>
          <button class="btn btn-primary account-status-btn" onclick={() => { page = "plans"; }}>立即激活套餐</button>
        </div>
      {:else}
        <div class="account-status-card account-status-active">
          <div class="account-status-title">当前为「已激活」状态</div>
          <p class="account-status-desc">
            云端 AI (文字图片都能看懂) 已启用。客户发送的所有消息 (文字 / 图片 / 文件) 都由云端 AI (文字图片都能看懂) 自动思考后实时回复,
            支持图片内容理解、文档解析、多轮上下文、人设风格、知识库匹配。
          </p>
        </div>
      {/if}
    </section>

  {:else if page === "kb"}
    <section>
      <div class="section-title">资料</div>
      <!-- v5.6.0 (老板 9/6 拍板): 资料 = 知识库/学习资料/发送素材 三 tab 合页, 用户一眼明白 -->
      <div class="row" style="margin-bottom: 10px; gap: 6px;">
        <button class="btn btn-sm" class:btn-primary={kbTab === "library"} onclick={() => (kbTab = "library")}>知识库</button>
        <button class="btn btn-sm" class:btn-primary={kbTab === "learn"} onclick={() => { kbTab = "learn"; mediaKindFilter = "all"; refreshMedia(); }}>学习资料</button>
        <button class="btn btn-sm" class:btn-primary={kbTab === "send"} onclick={() => { kbTab = "send"; mediaKindFilter = "all"; refreshMedia(); }}>发送素材</button>
      </div>
      <!-- v5.6.1: 每 tab 顶部一句说明 (老板 9/6 ①要求重写) -->
      {#if kbTab === "library"}
        <p class="hint">
          知识库 = AI 的记忆库, 每条 = 一个问题 + 一个答案。回复时 AI 永远参考它、用自己的口吻作答。优先级: 你手写的 &gt; 它学到的 &gt; 行业套包预装的 &gt; 通用基础。
        </p>
      {:else if kbTab === "learn"}
        <p class="hint">
          上传图片 / PDF / Word 等资料, AI 自动拆成一条条事实卡 (一卡一个价格 / 规格 / 时间), 您核对确认后才用于回复。数字对不上的卡会红字提醒。
        </p>
      {:else if kbTab === "send"}
        <p class="hint">
          客户索要资料 (公司介绍 / 产品彩页 / 公开价格表 / 客户须知等) 时, AI 自动从这里调取文件发给客户。<b>发送素材不参与学习</b>。最多 10 个文件, 单文件上限 50MB。
        </p>
      {/if}


      {#if kbTab === "library"}
        <!-- v5.6.1 (老板 9/7 ④⑤): 删"今日命中热力"与"词库坐标检索"调试卡 (embedding 双路检索保留在后台自动生效, 界面只留业务卡片) -->

        <!-- F2: KB 时效提醒 (kb_stale_count / kb_stale_ack_all) — 超过 30 天未核对的条目 -->
        {#if kbStaleCount > 0}
          <div class="kb-stale-bar">
            <span class="kb-stale-dot"></span>
            <span class="kb-stale-text">{kbStaleCount} 条知识库条目超 30 天未核对，价格/活动类信息可能过期</span>
            <button class="btn btn-secondary btn-sm" onclick={ackAllStale} disabled={kbStaleBusy}>
              {kbStaleBusy ? "标记中..." : "全部标记已核对"}
            </button>
          </div>
        {/if}
        {#if kbStaleNote}
          <p class="hint">{kbStaleNote}</p>
        {/if}

        <!-- F4: KB 待裁决 (kb_conflict_list / kb_conflict_resolve) — 新旧问答高度相似, 列表空则整卡隐藏 -->
        {#if kbConflicts.length > 0}
          <div class="kb-group">
            <div class="kb-group-h">
              <span class="kb-group-title">知识库待裁决</span>
              <span class="kb-group-hint">新学到的问答和已有条目高度相似，留哪个由您定</span>
            </div>
            {#each kbConflicts as c (c.id)}
              <div class="conflict-item">
                <div class="row" style="justify-content: space-between; align-items: center; gap: 8px; margin-bottom: 0;">
                  <span class="conflict-sim">相似度 {Math.round((Number(c.sim) || 0) * 100)}%</span>
                  <div class="row" style="gap: 6px; margin-bottom: 0;">
                    <button class="btn btn-primary btn-sm" onclick={() => resolveConflict(c, "keep_new")} disabled={kbConflictBusyId !== null}>留新</button>
                    <button class="btn btn-secondary btn-sm" onclick={() => resolveConflict(c, "keep_old")} disabled={kbConflictBusyId !== null}>留旧</button>
                    <button class="btn btn-secondary btn-sm" onclick={() => resolveConflict(c, "keep_both")} disabled={kbConflictBusyId !== null}>都留</button>
                  </div>
                </div>
                <div class="conflict-cols">
                  <div class="conflict-col">
                    <div class="conflict-col-tag">新</div>
                    <div class="kb-q">{c.new_q}</div>
                    <div class="kb-a">{c.new_a}</div>
                  </div>
                  <div class="conflict-col">
                    <div class="conflict-col-tag">旧</div>
                    <div class="kb-q">{c.old_q}</div>
                    <div class="kb-a">{c.old_a}</div>
                  </div>
                </div>
              </div>
            {/each}
            {#if kbConflictNote}<p class="hint" style="margin: 8px 0 0;">{kbConflictNote}</p>{/if}
          </div>
        {/if}

      <!-- 行业套包 (kb_pack): 三选一激活; 列表完全由 kb_pack_list_available 驱动, 未来加新行业包无需改前端 -->
      <div class="kb-group">
        <div class="kb-group-h">
          <span class="kb-group-title">行业套包</span>
          <span class="kb-group-hint">选择行业方案：话术 + 人设一键换；下方知识库始终作为 AI 的参考</span>
        </div>
        {#snippet packCard(p)}
            <div class="card card-select {p.active ? 'active' : ''}" style="cursor: default;">
              <div class="card-title">{p.name}</div>
              <div class="card-desc">{p.description}</div>
              <div class="card-meta">{p.entry_count} 条话术 · {p.business_entry_count || 0} 条业务知识 · 人设: {personaName(kbPackOverrides[p.industry] || p.persona_id) || p.persona_name || "包内置"}</div>
              <div class="card-actions">
                {#if p.active}
                  <button class="btn btn-secondary btn-sm" disabled>● 使用中</button>
                {:else}
                  <button class="btn btn-primary btn-sm" onclick={() => applyKbPack(p)} disabled={kbPackBusy}>
                    {kbPackBusy ? "切换中…" : "启用"}
                  </button>
                {/if}
                <button class="btn btn-secondary btn-sm" onclick={() => openPackEditor(p)}>条目管理</button>
                <button class="btn btn-secondary btn-sm" onclick={() => packPersonaDlg = { kind: "industry", industry: p.industry, picking: false }}>人设</button>
              </div>
            </div>
        {/snippet}
        <div class="card-grid">
          <!-- A19 方案卡: 通用基础 = 第 8 张卡, "卸载行业包"被它取代 -->
          <div class="card card-select {!kbPacks.some(x => x.active) ? 'active' : ''}" style="cursor: default;">
            <div class="card-title">通用基础方案</div>
            <div class="card-desc">通用话术 + 基础客服人设，未选行业时的默认方案</div>
            <div class="card-meta">人设: {personaName(kbGenericPersona || "pack_common") || "通用接待"}</div>
            <div class="card-actions">
              {#if !kbPacks.some(x => x.active)}
                <button class="btn btn-secondary btn-sm" disabled>● 使用中</button>
              {:else}
                <button class="btn btn-primary btn-sm" onclick={unloadKbPack} disabled={kbPackBusy}>
                  {kbPackBusy ? "切换中…" : "启用"}
                </button>
              {/if}
              <button class="btn btn-secondary btn-sm" onclick={() => packPersonaDlg = { kind: "generic", picking: false }}>人设</button>
            </div>
          </div>
          {#each kbPacksCore as p (p.industry)}
            {@render packCard(p)}
          {/each}
        </div>
        {#if kbPacksMore.length > 0}
          <div class="row" style="margin-top: 10px; margin-bottom: 0;">
            <button class="btn btn-secondary btn-sm" onclick={() => (kbPacksMoreOpen = !kbPacksMoreOpen)}>
              {kbPacksMoreOpen ? "收起更多行业" : `更多行业（${kbPacksMore.length}）`}
            </button>
            {#if kbMoreActive}<span class="hint" style="margin: 0 0 0 8px;">当前在用的方案已置顶</span>{/if}
          </div>
          {#if kbPacksMoreOpen}
            <div class="card-grid" style="margin-top: 10px;">
              {#each kbPacksMore as p (p.industry)}
                {@render packCard(p)}
              {/each}
            </div>
          {/if}
        {/if}
        {#if kbPacks.length === 0}
          <div class="empty-sm">暂无可用行业套包</div>
        {/if}
        {#if kbPackNote}<div class="row" style="margin-top: 10px; margin-bottom: 0;"><span class="hint" style="margin: 0;">{kbPackNote}</span></div>{/if}
      </div>

      <!-- A13-2: AI 建议 (kb_suggest): 未命中问答对自动积累, 采纳后永久进 auto 知识库 -->
      <div class="kb-group">
        <div class="kb-group-h">
          <span class="kb-group-title">AI 建议</span>
          <span class="kb-group-hint">客户问了、知识库没答上的问题会攒在这里；点采纳 → 永久进入知识库（来源: 它学到的）</span>
        </div>
        <div class="card-grid" style="grid-template-columns: 1fr;">
          {#each kbSuggestions as s (s.id)}
            <div class="card" style="cursor: default;">
              <div class="card-title">「{s.q}」</div>
              <div class="card-meta">{#if s.count >= 3}高频 · {/if}问了 {s.count} 次 · {sugRelTime(s.last_seen)}</div>
              <div class="card-desc" title={s.a}>{sugTrunc(s.a)}</div>
              <div class="card-actions">
                <button class="btn btn-primary btn-sm" onclick={() => adoptSuggestion(s)}
                        disabled={adoptingId !== null}>
                  {adoptingId === s.id ? "生成中…" : "采纳"}
                </button>
                <button class="btn btn-secondary btn-sm" onclick={() => ignoreSuggestion(s)}
                        disabled={adoptingId !== null}>忽略</button>
              </div>
            </div>
          {/each}
        </div>
        {#if kbSuggestions.length === 0}
          <div class="empty-sm">客户问了 AI 没把握的问题，会自动攒在这里</div>
        {/if}
        {#if kbSugNote}<p class="hint" style="margin: 8px 0 0;">{kbSugNote}</p>{/if}
      </div>

      <!-- 老板 8/27 17:14+ 拍板: 资料 = 知识库, 手动添加结构化文字 KB; A20 统一叙事 -->
      <div class="kb-add-card">
        <div class="sub-title">教 AI 一条知识（问题 + 答案）{#if kbPacks.some((p) => p.active)}<span class="hint" style="margin-left: 8px;">→ 存入当前方案「{kbPacks.find((p) => p.active).name}」的业务知识库</span>{/if}</div>
        <input bind:value={kbQInput} placeholder="问题, 如: 你们的退货政策是什么" />
        <textarea bind:value={kbAInput} rows="3" placeholder="答案, 如: 支持7天无理由退货, 请在收到商品后联系客服"></textarea>
        <div class="row">
          <select bind:value={kbScopeInput} title="这条知识给谁用">
            <option value="shared">两条线都用</option>
            <option value="weixin">只给个人微信</option>
            <option value="wecom">只给企业微信</option>
          </select>
          <button class="btn btn-primary" onclick={addManualKb}>保存到知识库</button>
          <button class="btn btn-secondary" onclick={loadKb}>刷新</button>
          {#if kbNote}<span class="hint">{kbNote}</span>{/if}
        </div>
        <p class="hint" style="margin: 8px 0 0;">{#if kbPacks.some((p) => p.active)}启用行业方案时, 这里教的会存入该方案的业务知识库 (只在用这个方案时生效, 换方案自动换知识); 没用方案时存入通用知识库 (两边都生效)。{:else}保存后进入通用知识库 (来源: 你手写的, 优先级最高, 两条线都生效)。{/if}学习资料 tab 上传图片/PDF、AI 建议点采纳, 仍进入通用知识库。</p>
      </div>

      <!-- A16(老板 9/3): 内置方法论/内置业务兜底两组已整体移除 (63 条不再加载, 见 kb.rs A16 注释) -->

      <div class="sub-title">知识库 · 我教它的 ({kbGeneral.length + kbAuto.length})</div>
      {#each kbGeneral as e}
        <div class="kb-item">
          <div class="kb-q">{e.q}</div>
          {#if kbEditing?.kind === "manual" && kbEditing.q === e.q}
            <textarea bind:value={kbEditA} rows="3" placeholder="修改后的答案"></textarea>
            <div class="row" style="gap:6px;">
              <button class="btn btn-primary btn-sm" onclick={saveEditKb} disabled={kbEditBusy}>{kbEditBusy ? "保存中…" : "保存"}</button>
              <button class="btn btn-secondary btn-sm" onclick={cancelEditKb} disabled={kbEditBusy}>取消</button>
            </div>
          {:else}
            <div class="kb-a">{e.a}</div>
            <div class="kb-tag">手写</div>
            {#if e.scope === "weixin"}<div class="kb-tag">仅个人微信</div>{:else if e.scope === "wecom"}<div class="kb-tag">仅企业微信</div>{/if}
            <div class="row" style="gap:6px;">
              <button class="btn btn-secondary btn-sm" onclick={() => startEditKb("manual", e.q, "", e.a)}>编辑</button>
              <button class="btn btn-danger btn-sm" onclick={() => removeManualKb(e.q)}>删除</button>
            </div>
          {/if}
        </div>
      {/each}
      {#each kbAuto as e}
        <div class="kb-item">
          <div class="kb-q">{e.q}</div>
          {#if kbEditing?.kind === "auto" && kbEditing.q === e.q && kbEditing.sourceRef === (e.source_ref || "")}
            <textarea bind:value={kbEditA} rows="3" placeholder="修改后的答案"></textarea>
            <div class="row" style="gap:6px;">
              <button class="btn btn-primary btn-sm" onclick={saveEditKb} disabled={kbEditBusy}>{kbEditBusy ? "保存中…" : "保存"}</button>
              <button class="btn btn-secondary btn-sm" onclick={cancelEditKb} disabled={kbEditBusy}>取消</button>
            </div>
          {:else}
            <div class="kb-a">{e.a}</div>
            <div class="kb-tag">学到</div>
            {#if e.scope === "weixin"}<div class="kb-tag">仅个人微信</div>{:else if e.scope === "wecom"}<div class="kb-tag">仅企业微信</div>{/if}
            <div class="row" style="gap:6px;">
              <button class="btn btn-secondary btn-sm" onclick={() => startEditKb("auto", e.q, e.source_ref || "", e.a)}>编辑</button>
              <button class="btn btn-danger btn-sm" onclick={() => removeAutoKb(e.q, e.source_ref || "")}>删除</button>
            </div>
          {/if}
        </div>
      {/each}
      {#if kbGeneral.length + kbAuto.length === 0}
        <div class="empty">知识库还空着。可在上方手写, 或在"学习资料"tab 上传图片/文件让 AI 学, AI 建议点采纳也会进这里</div>
      {/if}
      {:else if kbTab === "learn"}
      {#if uploadNote}<div class="note">{uploadNote}</div>{/if}
      {#if csvNote && !csvDialog}<div class="note">{csvNote}</div>{/if}
      <div class="row">
        <button class="btn btn-primary" onclick={() => uploadMedia("learn")} disabled={uploadBusy || csvBusy}>
          {uploadBusy ? "学习中..." : "上传学习素材"}
        </button>
        <button class="btn btn-secondary" onclick={() => (csvDialog = true)} disabled={csvBusy || uploadBusy}>
          导入聊天 CSV
        </button>
      </div>
      <!-- 分类筛选 (9/10 去掉"表情包"分类; v5.7.6 老板拍板去掉"视频" — 视频不进学习库) -->
      <div class="row" style="margin-bottom: 10px; gap: 6px;">
        {#each ["all", "image", "file"] as kf (kf)}
          <button class="btn btn-sm" class:btn-primary={mediaKindFilter === kf} onclick={() => mediaKindFilter = kf}>{kindLabel(kf)}</button>
        {/each}
      </div>
      <!-- v5.6.1 (老板 9/7 ①): 学习进度面板 — 之前单份解析 10~30 秒零反馈, 商家以为软件卡死 -->
      {#if learnProgress}
        <div class="learn-progress">
          <div class="learn-progress-text">
            正在学第 {learnProgress.done + 1}/{learnProgress.total} 份: {learnProgress.filename}
            · 已用 {learnProgress.tick} 秒 (每份约 10~30 秒, 属正常)
          </div>
          <div class="learn-bar"><i style="width:{Math.round((learnProgress.done / learnProgress.total) * 100)}%"></i></div>
          <div class="learn-bar learn-bar-active"><i></i></div>
          <div class="hint" style="margin: 6px 0 0;">窗口没有卡住 — 资料在逐份解析中, 学完的会出现在下方"待核对事实卡", 期间可正常使用软件</div>
        </div>
      {/if}
      <div class="card-grid">
        {#each filteredMediaItems as m (m.source_ref)}
          <div class="card" class:card-missing={m.file_missing}>
            <div class="card-icon"><Icon name={m.file_missing ? "warn" : "folder"} size={20} /></div>
            <div class="card-title">{m.filename}</div>
            <div class="card-desc">{m.kb_q || "学习中..."}</div>
            <!-- v5.14 (老板 8/31 16:56+ 拍板): 文件丢失提示 + 修复建议 -->
            {#if m.file_missing}
              <div class="card-warn">⚠️ 源文件已丢失，请重新上传</div>
            {/if}
            <button class="btn btn-danger btn-sm" onclick={() => deleteMedia(m.source_ref)}>删除</button>
          </div>
        {/each}
      </div>
      {#if filteredMediaItems.length === 0}
        <div class="empty">{mediaKindFilter === "all" ? "暂无学习资料。点上方\"上传学习素材\"按钮开始" : `该分类下暂无学习资料`}</div>
      {/if}

      <!-- A29: 事实卡核对向导 -->
      {#if pendingCards.length > 0}
        <div class="section-title" style="margin-top: 24px;">待核对事实卡 ({pendingCards.length})</div>
        <p class="hint">逐条确认后才能用于自动回复；数字存疑的卡必须先修正才能采纳。</p>
        {#if factNote}<div class="note">{factNote}</div>{/if}
        {#if factSourceOptions.length > 1}
          <div class="row" style="margin-bottom: 10px; gap: 6px; align-items: center;">
            <span class="hint" style="margin: 0;">来源筛选:</span>
            <select bind:value={factSourceFilter} style="width: 280px; flex: none;" title="按来源会话过滤待核对卡">
              <option value="">全部来源（{pendingCards.length} 张）</option>
              {#each factSourceOptions as [opt, n] (opt)}
                <option value={opt}>{factSourceName(opt)}（{n} 张）</option>
              {/each}
            </select>
          </div>
        {/if}
        {#each pendingGroups as [ref, cards]}
          <div class="card" style="margin-bottom: 12px; padding: 12px;">
            <div class="row" style="justify-content: space-between; align-items: center;">
              <div class="card-title" style="margin: 0;">来源: {factSourceName(ref)}</div>
              <button class="btn btn-danger btn-sm" onclick={() => discardDoc(ref)}>整份丢弃</button>
            </div>
            <div class="list" style="margin-top: 8px;">
              {#each factVisible(ref, cards) as c}
                <div class="list-item" style="flex-direction: column; align-items: stretch;">
                  {#if factEditing && factEditing.id === c.id}
                    <!-- 编辑态 (老板 12-07 令「改时看到整段原文直接改, 不要变3个框」):
                         卡片结构不变; 原文对话只读展示作上下文; 答案用 textarea 直接改, 保存即落盘 -->
                    <div class="row" style="justify-content: space-between; align-items: center; gap: 8px;">
                      <div style="flex: 1;">
                        <strong>{c.topic}</strong> · {c.attr}
                      </div>
                      <div class="row" style="gap: 6px;">
                        <button class="btn btn-primary btn-sm" onclick={saveEdit} disabled={factBusyId === c.id}>保存</button>
                        <button class="btn btn-sm" onclick={() => factEditing = null}>取消</button>
                      </div>
                    </div>
                    {#if c.dialog}
                      <div class="hint" style="margin: 8px 0 2px;">原文对话 (只读, 作核对上下文):</div>
                      <div class="fact-dialog">{c.dialog}</div>
                    {/if}
                    <div class="hint" style="margin: 8px 0 2px;">答案 (直接改):</div>
                    <textarea class="rule-input" bind:value={factEditing.value} style="width: 100%; min-height: 56px; resize: vertical; line-height: 1.6;" placeholder="修改这条答案"></textarea>
                  {:else}
                    <div class="row" style="justify-content: space-between; align-items: center; gap: 8px;">
                      <div style="flex: 1;">
                        <strong>{c.topic}</strong> · {c.attr}：<span style={c.num_ok ? "" : "color: var(--danger); font-weight: 600;"}>{c.value}</span>
                        {#if !c.num_ok}<span style="color: var(--danger);">（数字与原文对不上，请修正）</span>{/if}
                        {#if c.aliases && c.aliases.length}<div class="hint" style="margin: 2px 0 0;">也叫: {c.aliases.join("、")}</div>{/if}
                        {#if c.source}<div class="hint" style="margin: 0;">出处: {c.source} · 置信 {Math.round(c.conf * 100)}%</div>{/if}
                      </div>
                      <div class="row" style="gap: 6px;">
                        <button class="btn btn-primary btn-sm" onclick={() => confirmCard(c.id)} disabled={factBusyId === c.id || !c.num_ok}>对</button>
                        <button class="btn btn-sm" onclick={() => startEdit(c)}>改</button>
                        <button class="btn btn-danger btn-sm" onclick={() => discardCard(c.id)} disabled={factBusyId === c.id}>删</button>
                      </div>
                    </div>
                    {#if c.dialog}
                      <div class="hint" style="margin: 6px 0 2px;">原文对话:</div>
                      <div class="fact-dialog">{c.dialog}</div>
                    {/if}
                  {/if}
                </div>
              {/each}
              {#if cards.length > FACT_PAGE && !factExpanded[ref]}
                <button class="btn btn-sm" style="margin-top: 8px;" onclick={() => factExpanded[ref] = true}>显示更多（本组还有 {cards.length - FACT_PAGE} 张）</button>
              {/if}
            </div>
          </div>
        {/each}
      {/if}
      {:else if kbTab === "send"}
      {#if uploadNote}<div class="note">{uploadNote}</div>{/if}
      <div class="row">
        <button class="btn btn-primary" onclick={() => uploadMedia("send")} disabled={uploadBusy}>
          {uploadBusy ? "登记中..." : "上传发送素材"}
        </button>
      </div>
      <!-- 表情包上传入口: 9/10 老板拍板删除该功能 → 入口撤掉 (后端 media_upload as_sticker 保留但不暴露) -->
      <!-- 分类筛选 (9/10 起去掉"表情包"分类 — 该功能已按老板拍板删除) -->
      <div class="row" style="margin-bottom: 10px; gap: 6px;">
        {#each ["all", "image", "video", "file"] as kf (kf)}
          <button class="btn btn-sm" class:btn-primary={mediaKindFilter === kf} onclick={() => mediaKindFilter = kf}>{kindLabel(kf)}</button>
        {/each}
      </div>
      <div class="card-grid">
        {#each filteredSendItems as m (m.source_ref)}
          <div class="card">
            <div class="card-icon"><Icon name="folder" size={20} /></div>
            <div class="card-title">{m.filename}</div>
            {#if editingSendRef === m.source_ref}
              <div class="row" style="margin-top: 6px;">
                <input class="input" style="flex: 1;" bind:value={sendDescDraft} placeholder="场景说明: 什么情况下发这份, 如 公司简介/彩页/公开价" />
                <button class="btn btn-primary btn-sm" onclick={() => saveSendDesc(m.source_ref)}>保存</button>
              </div>
            {:else}
              {#if m.is_default}
                <div class="card-desc" style="color: var(--ok, #16a34a); font-weight: 600;">★ 默认素材（客户只说"发个图片/发份资料"没点名时发它）</div>
              {/if}
              <div class="card-desc">{m.kb_q}</div>
              <div class="row" style="gap: 6px;">
                <button class="btn btn-sm" onclick={() => { editingSendRef = m.source_ref; sendDescDraft = m.kb_q; }}>改场景说明</button>
                <button class="btn btn-sm" class:btn-primary={m.is_default} onclick={() => setSendDefault(m.is_default ? "" : m.source_ref)}>
                  {m.is_default ? "取消默认" : "设为默认"}
                </button>
              </div>
            {/if}
            <button class="btn btn-danger btn-sm" onclick={() => deleteMedia(m.source_ref)}>删除</button>
          </div>
        {/each}
      </div>
      {#if filteredSendItems.length === 0}
        <div class="empty">{mediaKindFilter === "all" ? "发送库还是空的。客户索要的公司介绍/彩页/公开价格表等文件传这里" : "该分类下暂无发送素材"}</div>
      {/if}
      {/if}
    </section>

  {:else if page === "whitelist"}
    <section>
      <div class="section-title">名单</div>
      <!-- v5.6.0 (老板 9/6 拍板): 名单 = 白名单/黑名单/群聊@ 三 tab, tab 顺序按业务流: 准许→屏蔽→细分 -->
      <div class="row" style="margin-bottom: 10px; gap: 6px;">
        <button class="btn btn-sm" class:btn-primary={listsTab === "white"} onclick={() => (listsTab = "white")}>自动回复</button>
        <button class="btn btn-sm" class:btn-primary={listsTab === "black"} onclick={() => (listsTab = "black")}>不回复</button>
        <button class="btn btn-sm" class:btn-primary={listsTab === "group"} onclick={() => (listsTab = "group")}>群内@才回</button>
      </div>
      <!-- P1-7 (12-04 双线拆档): 名单按线独立 — 个微拉的黑名单不影响企微同名联系人, 反之亦然 -->
      {#if listsTab === "white" || listsTab === "black"}
        <div class="row" style="margin-bottom: 8px; gap: 6px; align-items: center;">
          <span class="hint">这条名单管哪端:</span>
          <button class="btn btn-sm" class:btn-primary={listLine === "weixin"} onclick={() => (listLine = "weixin")}>个微</button>
          <button class="btn btn-sm" class:btn-primary={listLine === "wecom"} onclick={() => (listLine = "wecom")}>企微</button>
        </div>
      {/if}
      {#if listNote}<div class="note" style="margin: 0 0 8px;">{listNote}</div>{/if}

      {#if listsTab === "white"}
        <p class="hint">这里放<b>想让 AI 自动回复</b>的人。把名字加进来, 他一来消息 AI 就替他回; 没加进来的按下方"没设置的人"规则处理。<b>点「加上这个人」立即生效</b>, 不用保存、不用重启。</p>
        <!-- v5.7.5 (9/11 老板拍板): 该开关真正交闸。开=仅名单; 关=全部回复。默认开
             P2-12 (12-04): 严格模式按线独立 — 读写 rulesFor(listLine), 保存落该线档案 -->
        <div class="rule-card">
          <div class="rule-card-head">
            <span class="rule-card-icon"><Icon name="shield" size={18} /></span>
            <span class="rule-card-title">{rulesFor(listLine).strict_whitelist ? "没设置的人：AI 不回" : "没设置的人：AI 也回"} ({lineLabel(listLine)})</span>
            <label class="rule-switch">
              <input type="checkbox" checked={rulesFor(listLine).strict_whitelist}
                     onchange={(e) => setStrict(listLine, e.currentTarget.checked)} />
              <span class="rule-switch-slider"></span>
            </label>
          </div>
          <p class="rule-card-desc">
            {#if rulesFor(listLine).strict_whitelist}
              开着 (推荐): AI 只回复你点进上面列表的人, <b>其他人一律不碰</b> — 防止误回私人聊天。
            {:else}
              关着: AI 会回复<b>所有</b>来信的人, 包括没设置过的。省心, 但风险自负。
            {/if}
          </p>
          {#if rulesFor(listLine).strict_whitelist}
            <div class="rule-warn">{lineLabel(listLine)}名单里 {whitelist.length} 人 · 其余不会自动回复</div>
          {:else}
            <div class="rule-warn">{lineLabel(listLine)}全部回复模式: 所有人 (含名单外) 都会自动回复</div>
          {/if}
        </div>
        <div class="row">
          <input bind:value={whitelistInput} placeholder="输入联系人名称" />
          <button class="btn btn-primary" onclick={addWhitelist}>加上这个人</button>
        </div>
        <div class="list">
          {#each whitelist as w}
            <div class="list-item">
              <span>{w}</span>
              <button class="btn btn-danger btn-sm" onclick={() => removeWhitelist(w)}>移出</button>
            </div>
          {/each}
        </div>
      {:else if listsTab === "black"}
        <p class="hint">这里放<b>永远不想让 AI 回复</b>的人 (同行、骚扰号)。加进来后, 无论上面的规则怎么设, AI 都不理他。点「加上这个人」立即生效。</p>
        <div class="row">
          <input bind:value={blacklistInput} placeholder="输入联系人名称" />
          <button class="btn btn-primary" onclick={addBlacklist}>加上这个人</button>
        </div>
        <div class="list">
          {#each blacklist as b}
            <div class="list-item">
              <span>{b}</span>
              <button class="btn btn-danger btn-sm" onclick={() => removeBlacklist(b)}>移出</button>
            </div>
          {/each}
        </div>
      {:else if listsTab === "group"}
        <p class="hint">群内@才回 = AI 在群聊里只在被 @ 到时才回复, 避免在长消息里抢话。设置你的"昵称", AI 通过昵称判断消息是不是 @ 你。</p>
        <div class="rule-card">
          <div class="rule-card-head">
            <span class="rule-card-icon"><Icon name="shield" size={18} /></span>
            <span class="rule-card-title">群聊仅回复 @我的消息</span>
            <span class="note" style="margin: 0;">已开启</span>
          </div>
          <!-- 终审 9/22: 原"开关"是纯装饰 (不连后端不落盘, 后端写死"必须被@才回"), 两档都骗人 → 撤开关改如实说明 -->
          <p class="rule-card-desc">AI 只在群聊里被 @ 时才回复; 昵称留空 = 不回复任何群聊。想聊的群请把昵称填在下面。</p>
        </div>
        <div class="card">
          <div class="setting-row">
            <span>我的昵称</span>
            <span class="hint">在群聊中, AI 只回复 @了这里填的昵称的消息。留空 = 跳过所有群聊。</span>
          </div>
          <div class="row">
            <input bind:value={myNickname} placeholder="如:老板 / 李总 / Boss" />
            <button class="btn btn-primary" onclick={saveNickname}>保存</button>
          </div>
        </div>
      {/if}
    </section>

  {:else if page === "plans"}
    <section>
      <div class="section-title">购买套餐</div>
      <!-- v5.6.0 (老板 9/6 拍板): 重新组织说明 — 先讲"怎么算额度", 再讲"套餐怎么选", 末尾 FAQ -->
      <p class="hint">
        套餐额度<b>按月一次性全额释放</b> (12-02 起不再有周分批), 从你激活时刻起算每月同日刷新。额度按每条 AI 成功生成的回复计 1 条, 手动回复与关键词固定回复不计; 知识库命中在正常状态下也由 AI 组织回复、同样计 1 条。<b>额度用完即停止自动回复</b>, 买加油包或升级后立即恢复, 无须重启。微信扫码支付, 一般几分钟内到账, 以页面状态为准。
      </p>
      {#if plans.length === 0}
        <div class="empty">
          套餐列表没拉到 (网络波动或启动期瞬态失败)
          <button class="btn btn-sm" style="margin-left: 12px;" onclick={loadPlans}>重新加载</button>
        </div>
      {:else}
        {@const byId = Object.fromEntries(plans.map(p => [p.id, p]))}
        {#if quota && ["标准版", "专业版", "畅享版"].includes(quota.tier)}
          <div class="quota-pack">
            <div>
              <b>加油包 ¥19.9 / 500 条 × {packQtySel}</b>
              <div class="hint">永久有效 · <b>没用完不会清零</b> · 一次最多买 99 包 · 共 +{(500 * packQtySel).toLocaleString("en-US")} 条</div>
            </div>
            <!-- 12-01 定价终令: 单一加油包 + 数量选择 (1-99) -->
            <div class="pack-qty-picker">
              <button class="btn btn-sm" disabled={payBusy || packQtySel <= 1} onclick={() => { packQtySel = Math.max(1, packQtySel - 1); }} title="减少数量">−</button>
              <input class="pack-qty-input" type="number" min="1" max="99" step="1" value={packQtySel} disabled={payBusy}
                onchange={(e) => { const n = parseInt(e.target.value, 10); packQtySel = Number.isFinite(n) ? Math.max(1, Math.min(99, n)) : 1; }} />
              <button class="btn btn-sm" disabled={payBusy || packQtySel >= 99} onclick={() => { packQtySel = Math.min(99, packQtySel + 1); }} title="增加数量">＋</button>
            </div>
            <button class="btn btn-primary btn-sm" disabled={payBusy} onclick={() => buyPlan("pack500_std", packQtySel)}>购买加油包</button>
          </div>
        {/if}
        <!-- v5.6.0 (9/6 老板反馈"眼花缭乱"): 年卡3卡+月季6卡收成 4档×3周期套餐表, 点格选中, 后端 plans 零改动
             12-01 定价终令: 只卖月卡+年卡 (季卡停售, 服务端 hidden 过滤), 表格去掉季付列 -->
        <table class="plan-table">
          <thead>
            <tr><th>套餐</th><th>月付</th><th>年付 · 充10送2</th></tr>
          </thead>
          <tbody>
            {#each [["trial", "免费版", "永久免费 · 每天 20 条"], ["std", "标准版", "2,000 条/月"], ["pro", "专业版", "6,000 条/月"], ["unl", "畅享版", "2 万条/月"]] as [tierKey, tierName, tierQuota]}
              <tr class:hot={tierKey === "pro"}>
                <td class="pt-name">
                  {tierName}
                  {#if tierKey === "pro"}<span class="pt-star">首选</span>{/if}
                  <small>{tierQuota}</small>
                </td>
                {#each [["monthly", "月"], ["yearly", "年"]] as [cycle, cycName]}
                  {@const pid = `${tierKey}_${cycle}`}
                  {@const p = byId[pid]}
                  <td class="pt-cell" class:selected={selectedPlan === pid} onclick={() => p && (selectedPlan = pid)}>
                    {#if p}
                      <b>¥{p.price}</b>
                      <small>/ {cycName}</small>
                    {:else}
                      <span class="pt-dash">—</span>
                    {/if}
                  </td>
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
        {#if authErr}<div class="auth-err">{authErr}</div>{/if}
        <!-- M3: 报价行 — 服务端算好的动作+金额 (续费顺延/补差升级/抵扣换购/降级拒绝) -->
        {#if planQuote && planQuote.action !== "new"}
          <div class="quote-line" class:quote-reject={planQuote.action === "reject"}>
            <b>{planQuote.action === "renew" ? "续费顺延" : planQuote.action === "buyup" ? "升档补差" : planQuote.action === "upgrade" ? "抵扣换购" : "不可购买"}</b>
            <span>{planQuote.message || (planQuote.action === "upgrade" ? `抵扣¥${planQuote.credit}, 实付¥${planQuote.pay}` : "")}</span>
          </div>
        {/if}
        <button class="auth-btn primary buy-btn" disabled={payBusy || (planQuote && planQuote.action === "reject")} onclick={() => buyPlan(selectedPlan)}>
          {payBusy ? "创建订单中..." : buyLabel}
        </button>
        <details class="plan-faq">
          <summary>额度规则说明</summary>
          <p>· 套餐额度按月一次性全额释放, 从激活日起每月同日刷新 (12-02 起已取消周分批)</p>
          <p>· 按每条 AI 成功生成的回复计 1 条, 手动回复与关键词固定回复不计</p>
          <p>· <b>额度用完即停止自动回复</b> — 买加油包 (¥19.9/500 条, 永久有效不清零) 或升级套餐立即恢复; 什么都不买的话, 次月额度刷新后自动继续</p>
          <p>· 资料学习 (上传图片/PDF 让 AI 学): 每学 1 份资料消耗 5 条消息额度 (与回复共用同一个额度池)</p>
          <p>· 推荐有礼: 朋友用你的推荐码注册成功, 你俩各得 500 条回复额度, 有效期 1 个月 (「账号」页查看)</p>
          <p>· 年卡 7 天内且用量未超 50 条可退</p>
        </details>
        <p class="plans-tip">支付完成后套餐自动激活, 无须刷新页面; 额度未激活期间新消息不会自动回复, 激活后立即恢复</p>
      {/if}
    </section>

  {:else if page === "settings"}
    <section>
      <div class="section-title">设置</div>
      <!-- P2 公众号模块 (9/30): 设置页双 tab; v5.9.50 加「企业微信」; v5.9.53 (老板 10/2 令) 两 tab 收敛为网页控制台入口, 软件不再显示任何设置内容 -->
      <div class="row" style="margin-bottom: 10px; gap: 6px;">
        <button class="btn btn-sm" class:btn-primary={settingsTab === "general"} onclick={() => (settingsTab = "general")}>常规设置</button>
        <button class="btn btn-sm" class:btn-primary={settingsTab === "gzh"} onclick={() => (settingsTab = "gzh")}>公众号</button>
        <button class="btn btn-sm" class:btn-primary={settingsTab === "qywx"} onclick={() => (settingsTab = "qywx")}>企业微信</button>
      </div>
      {#if settingsTab === "general"}

      <!-- v5.3 (老板 17:45+ 拍板): 主题切换 -->
      <div class="card">
        <div class="setting-row">
          <span>主题</span>
          <span class="hint">跟随系统自动适配</span>
          <div class="theme-buttons">
            <button class="theme-btn {theme === 'light' ? 'active' : ''}" onclick={() => applyTheme('light')}>亮</button>
            <button class="theme-btn {theme === 'dark' ? 'active' : ''}" onclick={() => applyTheme('dark')}>暗</button>
            <button class="theme-btn {theme === 'system' ? 'active' : ''}" onclick={() => applyTheme('system')}>跟随</button>
          </div>
        </div>
      </div>

      <!-- v5.7.0 (老板 9/7 拍板): 软件更新 (热更新 + 启动自检缓存) -->
      <div class="card">
        <div class="setting-row">
          <span>软件更新</span>
          <span class="hint">
            {#if updater.state === "checking"}
              正在检查…
            {:else if updater.state === "downloading"}
              {#if dlProgress?.phase === "installing"}正在安装更新，软件将自动重启…
              {:else if dlProgress?.phase === "verifying"}正在校验安装包…
              {:else if dlProgress?.total}正在下载 {Math.round(dlProgress.percent)}%
              {:else if dlProgress?.got}正在下载 {fmtSize(dlProgress.got)}
              {:else}正在下载安装包…{/if}
            {:else if updater.cachedInfo && isRemoteNewer(updater.cachedInfo.version, appVersion)}
              发现新版 v{updater.cachedInfo.version}（当前 v{appVersion || "未知"}）
            {:else if updater.lastCheckAt}
              已是最新{appVersion ? ` v${appVersion}` : ""}（{updater.lastCheckAt}）
            {:else}
              启动时自动检查云端更新
            {/if}
          </span>
          {#if updater.state === "idle" || updater.state === "done"}
            <button class="primary" disabled={updater.state === "checking"} onclick={checkForUpdate}>
              检查更新
            </button>
          {/if}
        </div>
        {#if updater.cachedInfo && isRemoteNewer(updater.cachedInfo.version, appVersion) && updater.state === "idle"}
          <div class="setting-row">
            <span class="hint">{updater.cachedInfo.changelog || "无更新说明"}</span>
            <div class="row" style="display:flex;gap:8px;">
              <button class="primary" onclick={startUpdate}>立即更新</button>
              <button onclick={dismissUpdate}>下次提醒</button>
            </div>
          </div>
        {/if}
        {#if updater.state === "downloading"}
          <div class="setting-row" style="flex-direction:column;align-items:stretch;gap:6px;">
            <!-- v5.8.16: 让客户看见"在动" —— 百分比 + 已下载/总量 + 速度 + 剩余时间 -->
            <div class="dl-bar"><i style={'width:' + (dlProgress?.total ? Math.min(100, dlProgress.percent) : ((dlProgress?.phase === "verifying" || dlProgress?.phase === "installing") ? 100 : 0)) + '%'}></i></div>
            <span class="hint">
              {#if dlProgress?.phase === "installing"}
                正在安装更新，软件将自动重启…
              {:else if dlProgress?.phase === "verifying"}
                下载完成，正在校验安装包…
              {:else if dlProgress?.got}
                已下载 {fmtSize(dlProgress.got)}{dlProgress.total ? ` / ${fmtSize(dlProgress.total)}` : ""} · 速度 {fmtSpeed(dlProgress.speed_bps)} · 预计剩余 {fmtEta(dlProgress.eta_secs)}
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
            <!-- 终审 9/22: 补"装完怎么继续" — 旧版客户手动装完找不到入口只会慌着重装 -->
            <span class="hint">下载慢或失败时，可用浏览器直接下载（支持断点续传）。下载完双击安装包，装完桌面图标打开即是新版：</span>
            <div class="row" style="display:flex;gap:8px;">
              <button onclick={openManualDownload}>手动下载</button>
              {#if updater.state === "downloading"}
                <button onclick={() => { stopDlWatch(); updater.state = "idle"; }}>停止并稍后</button>
              {/if}
            </div>
          </div>
        {/if}
        {#if updater.error}
          <div class="setting-row">
            <span style="color:#c0392b">⚠ {updater.error}</span>
          </div>
        {/if}
      </div>

      <!-- v5.6.0 (老板 9/6 拍板): 我的昵称已迁到"名单 → 群聊@"tab, 设置页不再重复 -->

      <!-- v5.9.84 (老板拍板 3 档模式选择器): 替换原隐晦"自动发送 开/关", 与后端 ReplyMode 一一对应。 -->
      <div class="card">
        <div class="setting-row mode-card-row">
          <div class="mode-card-head">
            <span>接待模式</span>
            <div class="mode-seg" role="radiogroup" aria-label="接待模式">
              {#each REPLY_MODES as m}
                <button
                  type="button"
                  class="mode-seg-btn"
                  class:active={replyMode === m.id}
                  aria-pressed={replyMode === m.id}
                  onclick={() => setReplyMode(m.id)}
                >{m.label}{#if m.id === "collab"}<span class="mode-seg-tag">默认</span>{/if}</button>
              {/each}
            </div>
          </div>
          <span class="hint">
            {#if replyMode === "full_auto"}
              全托管 · AI 自动发送回复；遇到退赔、投诉或拿不准的话题也不停答让位或弹窗提醒（仍保留双线 AI 互聊熔断防烧额度）
            {:else if replyMode === "draft"}
              人工草稿 · AI 把回复打进当前微信/企微输入框、不按回车，由你过目后按回车发出（带资料/语音的消息仍自动发；多段拆条自动合并成多行一次过目）
            {:else}
              人机协作 · AI 自动发送回复；遇到退赔、投诉或拿不准的话题自动停答 3 分钟并弹窗通知你人工接手
            {/if}
          </span>
        </div>
      </div>

      <!-- v5.9.0 (老板 9/16 拍板): 声音复刻 — 用店主自己的声音接待客户 -->
      <!-- 老板原话: "用我的声音去接待用户发语音，真假难辨"; 专业/无限专属, 1语音=3文字 -->
      <div class="card">
        <div class="setting-row">
          <span style="display:inline-flex;align-items:center;gap:8px;">
            <Icon name="mic" size={17} />语音回复
          </span>
          <span class="hint">
            {#if !planAllowsProFeature()}
              专业版 / 畅享版专属
            {:else if !voiceCable}
              <!-- v5.9.11 (客户实报"语音开关显示灰色关, 点了没反应"):
                   旧文案只说"需要虚拟声卡", 客户看不出开关为什么点不动、也不知道当前到底开没开。
                   补齐三件事: ①说清开关是"暂时点不动"不是"关着" ②给下载入口 ③给"装完点这里"
                   的重新检测按钮 (检测只在启动跑一次, 装完不重启软件就永远灰着)。 -->
              已{voiceProfile?.enabled ? "开启" : "关闭"} · 但本机还没装虚拟声卡，开关暂时点不动
            {:else if voiceProfile?.enabled}
              开启中 · AI 回复将用「{voiceProfile?.voice_name || "默认音色"}」发语音（按 3 条计费）
            {:else}
              关闭中 · 开启后 AI 回复自动转成语音发送
            {/if}
          </span>
          {#if planAllowsProFeature()}
            <button class="toggle {voiceProfile?.enabled ? 'on' : ''}" disabled={!voiceCable} onclick={() => setVoiceMode(!voiceProfile?.enabled)}>
              {voiceProfile?.enabled ? "开" : "关"}
            </button>
          {:else}
            <button class="btn btn-secondary btn-sm" onclick={() => requirePro("语音回复")}>升级解锁</button>
          {/if}
        </div>
        {#if planAllowsProFeature()}
          <!-- v5.9.2 (老板 9/17): 音色从 2 个扩到 8 个 (2男6女), 竖排换行网格 —
               8 个按钮挤一行会撑破卡片; 每行 3 个, 视觉上是"挑声音"而不是"一排开关" -->
          <div class="setting-row" style="margin-top:8px; align-items:flex-start;">
            <span class="hint" style="padding-top:6px;">音色</span>
            <div style="display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:8px;flex:1;">
              {#each VOICE_PRESETS as p}
                <button
                  class="btn btn-sm {voiceProfile?.voice === p.id ? 'btn-primary' : 'btn-secondary'}"
                  style="white-space:nowrap;overflow:hidden;text-overflow:ellipsis;"
                  title={p.label}
                  onclick={() => pickVoice(p.id, p.label)}>{p.label}</button>
              {/each}
              <button
                class="btn btn-sm {voiceProfile?.voice === voiceProfile?.cloned_voice_id && !!voiceProfile?.cloned_voice_id ? 'btn-primary' : 'btn-secondary'}"
                disabled={!voiceProfile?.cloned_voice_id}
                title={voiceProfile?.cloned_voice_id ? "" : "先录制并上传自己的声音"}
                onclick={() => pickVoice("mine", "我的声音")}>我的声音</button>
            </div>
          </div>
          <p class="hint" style="margin:6px 0 0;">
            点上方任一音色 → 按「试听」听效果。想要更像自己的声音, 用「录制我的声音」.
          </p>
          <!-- v5.9.1 (老板 9/17 拍板): 语音回复时机二选一 -->
          <div class="setting-row" style="margin-top:8px;">
            <span class="hint">语音回复时机</span>
            <div class="row" style="display:flex;gap:8px;flex:1;justify-content:flex-end;">
              <button
                class="btn btn-sm {(voiceProfile?.reply_mode || 'voice_for_voice') === 'voice_for_voice' ? 'btn-primary' : 'btn-secondary'}"
                onclick={() => setVoiceReplyMode("voice_for_voice")}>客户发语音时</button>
              <button
                class="btn btn-sm {voiceProfile?.reply_mode === 'all_voice' ? 'btn-primary' : 'btn-secondary'}"
                onclick={() => setVoiceReplyMode("all_voice")}>所有回复</button>
            </div>
          </div>
          <p class="hint" style="margin:6px 0 0;">
            「客户发语音时」= 对方发语音消息才用语音回复，文字消息仍回文字；「所有回复」= 每条 AI 回复都用语音发送。
            语音回复按 <b>1 条扣 3 条额度</b> 计。
          </p>
          <div class="row" style="display:flex;gap:8px;margin-top:8px;">
            <button class="btn btn-secondary btn-sm" onclick={openVoiceDlg}>
              {voiceMaterial?.has_material ? "重录声音" : "录制我的声音"}
            </button>
            <button class="btn btn-secondary btn-sm" disabled={voiceBusy || !voiceProfile?.voice} onclick={previewVoice}>试听</button>
            <button class="btn btn-secondary btn-sm" disabled={voiceBusy || !voiceProfile?.enabled} onclick={testVoiceSend}>测试一条</button>
          </div>
        {/if}
        {#if voiceNote}<p class="hint" style="margin: 8px 0 0;">{voiceNote}</p>{/if}
        {#if !voiceCable && planAllowsProFeature()}
          <!-- v5.9.11 (老板 9/18 拍板 A+B): VB-CABLE 随软件一键安装。
               旧链路要客户自己去官网下载驱动自己装 (客户报"找不到/不会装/装了不会认"一堆),
               现在驱动就在安装包里, 点一下装完当场重检。署名行是官方许可的硬性要求:
               用户必须能看出这是 VB-Audio 的免费捐赠软件 + 有捐赠渠道 (PROVENANCE.md 存证)。 -->
          <p class="hint" style="margin: 8px 0 0;">
            语音回复需要虚拟声卡 <b>VB-CABLE</b>（VB-Audio 出品的免费捐赠软件，官网 vb-audio.com）。
            {#if voicePack}已随本软件带好，点「一键安装」即可（中途会请 Windows 确认一次管理员权限，点『是』就行）。
            {:else}本安装包未随带驱动文件，请点「自己去装」到官网下载安装，装好后点「重新检测」，不用重启软件。{/if}
          </p>
          <div class="row" style="display:flex;gap:8px;margin-top:8px;">
            {#if voicePack}
              <button class="btn btn-primary btn-sm" disabled={voiceInstalling} onclick={installVbcable}>
                {voiceInstalling ? "正在安装，请稍候…" : "一键安装语音声卡"}
              </button>
            {/if}
            <button class="btn btn-secondary btn-sm" onclick={recheckVoiceCable}>重新检测</button>
            <button class="btn btn-secondary btn-sm" onclick={() => invoke("open_vbcable_download")}>自己去装</button>
          </div>
        {/if}
      </div>

      <!-- v5.6.0 (老板 9/6 拍板): 快捷键卡整张删除 (老板原话"快捷键不需要"; 全局 Ctrl+Enter 早删) -->
      <!-- 9/9 老板拍板: 服务连接卡整张删除; 关于卡整张删除 -->
      <!-- v5.9.3 (老板 9/17 拍板): 拟人输入引擎 — 状态可见 + 用户显式启用, 运行期永不自动弹 UAC -->
      <div class="card">
        <div class="setting-row">
          <span>拟人输入引擎</span>
          {#if !imeStatus}
            <span class="hint">检测中…</span>
          {:else if imeStatus.profile_ok}
            <span class="hint" style="color:#16a34a;">✓ 已启用 — 回复像真人一样逐字敲出</span>
            <!-- 12-06 老板令: 一键恢复 — 输入法列表里看不到/系统更新后通道又异常时自助重跑注册 (同 UAC 链) -->
            <button class="btn btn-secondary" onclick={repairIme} disabled={imeBusy}>
              {imeBusy ? "修复中…" : "一键恢复"}
            </button>
          {:else}
            <span class="hint" style="color:#d97706;">未启用 · 现用逐字键入（零剪贴板，仍建议启用拟人输入）</span>
            <button class="btn btn-secondary" onclick={() => { imeNote = ""; imeDlg = true; }}>启用</button>
          {/if}
        </div>
        {#if imeRepairNote}
          <div class="setting-row">
            <span class="hint" style={imeRepairOk ? "color:#16a34a;" : "color:#d97706;"}>{imeRepairNote}</span>
          </div>
        {/if}
      </div>
      <!-- v5.9.6 (老板 9/17 拍板): 天气查询 — 所在城市 + pro/unl 专属;
           让 AI 掌握真实世界信息(时间+天气) → 回复更拟人 -->
      <div class="card">
        <div class="setting-row">
          <span>天气查询</span>
          <span class="hint">
            {#if !planAllowsProFeature()}
              专业版功能 — 升级后 AI 回复可结合本地天气
            {:else if !weatherCity}
              填写所在城市后，AI 会知道当地天气（更拟人）
            {:else}
              已设置：{weatherCity}
            {/if}
          </span>
        </div>
        {#if planAllowsProFeature()}
          <div class="setting-row">
            <span class="hint">所在城市（天气查询使用）</span>
            <div class="row" style="display:flex;gap:8px;flex:1;justify-content:flex-end;">
              <input
                bind:value={weatherCityInput}
                placeholder="如：杭州"
                style="width:140px;"
                disabled={weatherBusy} />
              <button class="btn btn-secondary btn-sm" onclick={saveWeatherCity} disabled={weatherBusy}>
                {weatherBusy ? "保存中…" : "保存"}
              </button>
              <button class="btn btn-secondary btn-sm" onclick={testWeather} disabled={weatherBusy || !weatherCity}>
                {weatherBusy ? "查询中…" : "试查一下"}
              </button>
            </div>
          </div>
          {#if weatherNote}
            <div class="setting-row">
              <span class="hint" style={weatherNoteOk ? "color:#16a34a;" : "color:#c0392b;"}>{weatherNote}</span>
            </div>
          {/if}
          <p class="hint" style="margin:6px 0 0;">
            填了城市后，客户问"今天热不热""下雨吗"这类话，AI 能结合实时天气回答；不填则完全不影响正常使用。
          </p>
        {/if}
      </div>
      <!-- A24(老板 9/3): 问题反馈 — 收集日志+截图, 发邮件给技术支持 -->
      <div class="card">
        <div class="setting-row">
          <span>问题反馈</span>
          <span class="hint">遇到异常? 收集日志包发给我们, 方便定位问题</span>
        </div>
        <div class="row">
          <button class="btn btn-primary" disabled={reportBusy} onclick={collectReport}>{reportBusy ? "收集中…" : "收集日志"}</button>
          <button class="btn btn-secondary" onclick={openMail}>写邮件反馈</button>
        </div>
        {#if reportNote}<p class="hint" style="margin: 8px 0 0;">{reportNote}{#if reportDir} — 已尝试打开文件夹, 请把里面的文件作为附件发到 22109906@qq.com{/if}</p>{/if}
      </div>
      <!-- 9/20 老板拍板(排障地基): 最近处理记录 — 落库的处理痕迹, 客户说"没回"时翻这里 -->
      <div class="card">
        <div class="setting-row">
          <span>最近处理记录</span>
          <span class="hint">每条消息的处理结果（含没回复的原因），重启也保留</span>
        </div>
        <div class="row">
          <button class="btn btn-secondary" disabled={traceLoading} onclick={loadTrace}>{traceLoading ? "读取中…" : "查看最近记录"}</button>
        </div>
        {#if traceRows.length > 0}
          <div class="trace-list">
            {#each traceRows.slice(0, 30) as t (t.id)}
              <div class="trace-line">
                <span class="trace-time">{t.created_at ? t.created_at.replace("T", " ").slice(0, 19) : ""}</span>
                <span class="trace-badge trace-{t.outcome}">{t.outcome === "ok" ? "已回复" : t.outcome === "skipped" ? "未回复·跳过" : "未回复·失败"}</span>
                {#if t.chat_title}<span class="trace-chat">{t.chat_title}</span>{/if}
                <span class="trace-reason">{t.outcome === "ok" ? t.preview : t.reason}</span>
              </div>
            {/each}
          </div>
          <p class="hint" style="margin: 8px 0 0;">仅显示最近 30 条。若客户说"某条没回"，把对应时间和原因拍给技术支持。</p>
        {:else if !traceLoading}
          <p class="hint" style="margin: 8px 0 0;">点上面按钮读取最近的处理记录。</p>
        {/if}
      </div>
      <!-- A23: 用户协议与隐私政策查看入口 -->
      <div class="card">
        <div class="setting-row">
          <span>用户协议与隐私</span>
          <span class="hint">数据本地存储; 消息文本仅用于生成回复</span>
        </div>
        <div class="row">
          <button class="btn btn-secondary" onclick={() => legalDlg = "user"}>用户协议</button>
          <button class="btn btn-secondary" onclick={() => legalDlg = "privacy"}>隐私政策</button>
        </div>
      </div>
      {#if settingNote}<div class="note">{settingNote}</div>{/if}
      <!-- 9/9 老板拍板: 关于卡整张删除 -->
      <!-- 老板 8/27 02:30+ 拍板: 帮助按钮 + 弹窗显示帮助内容 (P0 轻量变更) -->
      <div class="card">
        <div class="setting-row">
          <span>帮助</span>
          <span class="hint">查看使用说明、自动回复名单、群聊设置</span>
          <button class="btn btn-secondary" onclick={() => showHelp = true}>
            <Icon name="help" size={16} />
            <span>查看帮助</span>
          </button>
        </div>
      </div>
      {/if}

      {#if settingsTab === "gzh"}
        <!-- v5.9.53 (老板 10/2 令「所有设置的内容不要在软件上显示, 直接让用户登录网页端」):
             绑定/话术/知识库发布/素材全部收进网页控制台, 软件里只留免登录跳转入口; tab 标题保持「公众号」。 -->
        <div class="card">
          {#if gzhErr}<p class="hint" style="color: var(--warn);">{gzhErr}</p>{/if}
          {#if gzhMsg}<p class="note">{gzhMsg}</p>{/if}
          <div class="setting-row" style="margin-top: 0;">
            <span><b>公众号 · 网页版控制台</b></span>
            <span class="hint">无需装软件 · 电脑关机公众号也在自动回复</span>
          </div>
          <p class="hint">绑定、话术、知识库发布、素材、续费全部在网页端配置；点下方按钮免登录直达，约 3 分钟完成接入（页内有图文教程）。</p>
          <div class="row" style="gap: 6px;">
            <button class="btn btn-primary" disabled={gzhJumping} onclick={gzhOpenConsole}>{gzhJumping ? "正在打开浏览器…" : "打开网页控制台（免登录直达）"}</button>
            <span class="hint">也可浏览器访问 dingdang.asia/microai/gzh</span>
          </div>
          <!-- 老板 10/4 令: 设置位加官方企业微信客服二维码 -->
          <div class="row" style="gap: 14px; margin-top: 12px; align-items: center;">
            <img src={wecomQr} alt="企业微信客服二维码" width="112" height="112" style="border-radius: 8px; background: #fff; padding: 6px; flex: none;" />
            <span class="hint">接入遇问题？微信扫码添加官方<strong>企业微信客服</strong>，人工一对一协助。</span>
          </div>
        </div>
      {/if}
      <!-- v5.9.53 企微 tab 同步收敛 (老板 10/2 令): 设置全在网页端, 软件只留跳转入口; tab 标题保持「企业微信」。 -->
      {#if settingsTab === "qywx"}
        <div class="card">
          {#if gzhErr}<p class="hint" style="color: var(--warn);">{gzhErr}</p>{/if}
          {#if gzhMsg}<p class="note">{gzhMsg}</p>{/if}
          <div class="setting-row" style="margin-top: 0;">
            <span><b>企业微信客服 · 网页版控制台</b></span>
            <span class="hint">无需装软件 · 电脑关机微信客服也在自动回复</span>
          </div>
          <p class="hint">绑定（两步、只填一个 Secret）、话术、知识库发布、发送素材、续费全部在网页端配置；点下方按钮免登录直达。</p>
          <div class="row" style="gap: 6px;">
            <button class="btn btn-primary" disabled={gzhJumping} onclick={gzhOpenConsole}>{gzhJumping ? "正在打开浏览器…" : "打开网页控制台（免登录直达）"}</button>
            <span class="hint">也可浏览器访问 dingdang.asia/microai/gzh</span>
          </div>
          <!-- 老板 10/4 令: 设置位加官方企业微信客服二维码 -->
          <div class="row" style="gap: 14px; margin-top: 12px; align-items: center;">
            <img src={wecomQr} alt="企业微信客服二维码" width="112" height="112" style="border-radius: 8px; background: #fff; padding: 6px; flex: none;" />
            <span class="hint">接入遇问题？微信扫码添加官方<strong>企业微信客服</strong>，人工一对一协助。</span>
          </div>
        </div>
      {/if}
    </section>

  {:else if page === "schedule"}
  <!-- 定时发送: 任务列表 + 新建/编辑 + 定时发送名单 + 运行记录 (后端 sched_* 命令) -->
    <section>
      <div class="section-title">定时发送</div>
      <p class="hint">到点自动把固定文案发给指定联系人（<b>单次 / 每天 / 每周</b>；多条内容按顺序<b>轮换</b>）。列表每 30 秒自动刷新；发送前可点任务上的「试发」验证一遍，不打扰客户。</p>
      {#if schedNote}<div class="note">{schedNote}</div>{/if}
      <div class="row">
        <button class="btn btn-primary" onclick={openSchedNew}>新建定时任务</button>
        <button class="btn btn-secondary" onclick={loadSchedule} disabled={schedLoading}>{schedLoading ? "刷新中…" : "刷新"}</button>
      </div>

      <!-- 1. 任务列表 -->
      {#if schedTasks.length === 0}
        <div class="empty">{schedLoading ? "定时任务加载中…" : "还没有定时任务，点上方「新建定时任务」创建一个"}</div>
      {:else}
        <div class="sched-task-list">
          {#each schedTasks as t (t.id)}
            <div class="rule-card">
              <div class="sched-task-head">
                <span class="sched-task-name">{t.name}</span>
                {#if t.missed}<span class="sched-badge missed">已错过·不补发</span>{/if}
                <span class="sched-badge" class:on={t.enabled}>{t.enabled ? "启用中" : "已停用"}</span>
              </div>
              <div class="sched-task-grid">
                <span class="sched-k">目标</span><span class="sched-v">{t.targets.join("、") || "—"}</span>
                <span class="sched-k">内容</span>
                <span class="sched-v">
                  {#if schedNextTextIdx(t) >= 0}
                    共 {t.texts.length} 条轮换 · 下次发第 {schedNextTextIdx(t) + 1} 条：{(t.texts[schedNextTextIdx(t)] || "").slice(0, 40)}{(t.texts[schedNextTextIdx(t)] || "").length > 40 ? "…" : ""}
                  {:else}
                    {(t.texts[0] || "").slice(0, 60)}{(t.texts[0] || "").length > 60 ? "…" : ""}
                  {/if}
                </span>
                <span class="sched-k">重复</span><span class="sched-v">{fmtSchedRepeat(t)}</span>
                <span class="sched-k">下次发送</span>
                <span class="sched-v"><b class="sched-cd">{fmtSchedCountdown(t)}</b>{#if t.enabled && t.next_fire_at}（{fmtSchedTime(t.next_fire_at)}）{/if}</span>
                <span class="sched-k">上次结果</span>
                <span class="sched-v">
                  {#if !t.last_fired_at && !t.last_reason}还没发过
                  {:else}{t.last_ok ? "✅" : "❌"} {t.last_fired_at ? fmtSchedTime(t.last_fired_at) : ""} {t.last_reason || ""}{/if}
                </span>
              </div>
              <div class="sched-task-ops">
                <button class="btn btn-sm" disabled={schedTestBusyId === t.id} onclick={() => testSched(t)}>{schedTestBusyId === t.id ? "试发中…" : "试发"}</button>
                <button class="btn btn-sm" onclick={() => openSchedEdit(t)}>编辑</button>
                <button class="btn btn-sm btn-danger" onclick={() => deleteSched(t)}>删除</button>
                <button class="btn btn-sm" onclick={() => toggleSched(t)}>{t.enabled ? "停用" : "启用"}</button>
              </div>
            </div>
          {/each}
        </div>
      {/if}

      <!-- 2. 定时发送名单 (chip 增删, 改完立即落盘) -->
      <div class="rule-card" style="margin-bottom: 14px;">
        <div class="rule-card-head">
          <span class="rule-card-icon"><Icon name="persona" size={18} /></span>
          <span class="rule-card-title">定时发送名单</span>
          <span class="sched-count">{schedNames.length} 人</span>
        </div>
        <p class="rule-card-desc">定时任务的目标推荐从这里维护；新建任务时手动输入的新名字也会自动加进来。</p>
        <div class="sched-chips">
          {#each schedNames as n, i (n + "#" + i)}
            <span class="sched-chip">{n}<button class="sched-chip-del" title="移出名单" onclick={() => removeSchedName(i)}>×</button></span>
          {/each}
          {#if schedNames.length === 0}<span class="hint" style="margin: 0;">名单为空</span>{/if}
        </div>
        <div class="rule-add">
          <input class="rule-input" placeholder="输入联系人名称" bind:value={schedNameInput}
            onkeydown={(e) => e.key === "Enter" && addSchedName()} />
          <button class="btn btn-secondary rule-add-btn" onclick={addSchedName} disabled={!schedNameInput.trim()}>加入名单</button>
        </div>
      </div>

      <!-- 3. 运行记录 -->
      <div class="rule-card">
        <div class="rule-card-head">
          <span class="rule-card-icon"><Icon name="folder" size={18} /></span>
          <span class="rule-card-title">运行记录</span>
          {#if schedRunTargets.length}
            <select class="sched-run-filter" bind:value={schedRunFilter} title="按目标过滤">
              <option value="">全部目标</option>
              {#each schedRunTargets as nm (nm)}<option value={nm}>{nm}</option>{/each}
            </select>
          {/if}
          <button class="btn btn-sm" onclick={loadSchedRuns} disabled={schedRunsLoading}>{schedRunsLoading ? "读取中…" : "刷新记录"}</button>
        </div>
        {#if schedRuns.length > 0}
          <div class="sched-runs-wrap">
            <table class="sched-runs">
              <thead>
                <tr><th>时间</th><th>目标</th><th>内容</th><th>结果</th><th>原因</th></tr>
              </thead>
              <tbody>
                {#each schedRunsFiltered as r, i (i)}
                  <tr>
                    <td class="sched-runs-time">{fmtSchedRunTime(r.created_at)}</td>
                    <td>{r.chat_title || "—"}</td>
                    <td class="sched-runs-preview">{r.preview || "—"}</td>
                    <td><span class="sched-outcome" class:ok={r.outcome === "scheduled_ok"} class:fail={r.outcome !== "scheduled_ok"}>{r.outcome === "scheduled_ok" ? "✅已发送" : "❌失败"}</span></td>
                    <td>{r.reason || "—"}</td>
                  </tr>
                {:else}
                  <tr><td colspan="5" class="hint" style="text-align:center;">该目标暂无记录</td></tr>
                {/each}
              </tbody>
            </table>
          </div>
          <p class="hint" style="margin: 8px 0 0;">仅显示最近 50 条。某条没发出去时，把这里的时间和原因拍给技术支持。</p>
        {:else}
          <p class="hint" style="margin: 0;">还没有运行记录。任务到点发送后会出现在这里。</p>
        {/if}
      </div>
    </section>

    <!-- 新建/编辑任务弹层 -->
    {#if schedEditorOpen && schedForm}
      <div class="sched-mask" onclick={closeSchedEditor}>
        <div class="sched-modal" onclick={(e) => e.stopPropagation()}>
          <div class="sched-modal-title">
            <span>{schedForm.id ? "编辑定时任务" : "新建定时任务"}</span>
            <button class="rule-del" title="关闭" onclick={closeSchedEditor}>×</button>
          </div>

          <div class="sched-form-row">
            <label class="sched-form-label" for="sched-f-name">任务名称</label>
            <input id="sched-f-name" class="sched-form-input" placeholder="如: 每天早上发早安" bind:value={schedForm.name} />
          </div>

          <div class="sched-form-row">
            <span class="sched-form-label">发送目标（可多选）</span>
            <div class="sched-target-pick">
              {#each schedContacts as c, i (String(c) + "#" + i)}
                <button type="button" class="sched-pick-chip" class:selected={schedForm.targets.includes(c)}
                  onclick={() => toggleSchedTarget(c)}>{c}</button>
              {/each}
              {#if schedContacts.length === 0}<span class="hint" style="margin: 0;">暂无候选联系人</span>{/if}
            </div>
            <div class="rule-add">
              <input class="rule-input" list="sched-contact-dl" placeholder="手动输入联系人名称"
                bind:value={schedForm.targetInput} onkeydown={(e) => e.key === "Enter" && addSchedTarget()} />
              <datalist id="sched-contact-dl">
                {#each schedContacts as c}<option value={c}></option>{/each}
              </datalist>
              <button type="button" class="btn btn-secondary rule-add-btn" onclick={addSchedTarget} disabled={!schedForm.targetInput.trim()}>添加</button>
            </div>
            <p class="hint" style="margin: 6px 0 0;">已选 {schedForm.targets.length} 人{schedForm.targets.length ? "：" + schedForm.targets.join("、") : ""}。手动输入的新名字将自动加入定时发送名单。</p>
          </div>

          <div class="sched-form-row">
            <span class="sched-form-label">发送内容（可多条，多条 = 按顺序轮换发送）</span>
            {#each schedForm.textsArr as txt, i}
              <div class="sched-text-item">
                {#if schedForm.id && schedForm.textsArr.length > 1 && i === ((schedForm.fire_count || 0) % schedForm.textsArr.length)}
                  <span class="sched-next-chip" title="按轮换规则, 下次到点发这条">下次</span>
                {/if}
                <textarea placeholder={schedForm.textsArr.length > 1 ? `第 ${i + 1} 条（轮换）` : "要发送的内容"} bind:value={schedForm.textsArr[i]}></textarea>
                <button type="button" class="rule-del" title="删除本条" onclick={() => removeSchedText(i)}>×</button>
              </div>
            {/each}
            <button type="button" class="btn btn-sm" onclick={addSchedText}>+ 加一条</button>
          </div>

          <div class="sched-form-row">
            <span class="sched-form-label">重复</span>
            <div class="sched-kind-row">
              <label><input type="radio" name="sched-kind" value="once" bind:group={schedForm.kind} />单次</label>
              <label><input type="radio" name="sched-kind" value="daily" bind:group={schedForm.kind} />每天</label>
              <label><input type="radio" name="sched-kind" value="weekly" bind:group={schedForm.kind} />每周</label>
            </div>
            {#if schedForm.kind === "once"}
              <div class="sched-at-row">
                <input class="sched-form-input" type="datetime-local" bind:value={schedForm.atLocal} style="max-width: 240px;" />
                <button type="button" class="btn btn-sm" onclick={() => schedQuickAt(1)}>1 分钟后</button>
                <button type="button" class="btn btn-sm" onclick={() => schedQuickAt(5)}>5 分钟后</button>
                <button type="button" class="btn btn-sm" onclick={() => schedQuickAt(60)}>1 小时后</button>
              </div>
            {:else}
              <div class="rule-time-row" style="margin-bottom: 8px;">
                <span class="rule-time-label">时间</span>
                <input class="rule-input rule-input-time" type="time" bind:value={schedForm.hhmm} />
              </div>
              {#if schedForm.kind === "weekly"}
                <div class="sched-week-row">
                  {#each [1, 2, 3, 4, 5, 6, 7] as d (d)}
                    <button type="button" class="sched-week-btn" class:selected={schedForm.weekdays.includes(d)}
                      onclick={() => toggleSchedWeekday(d)}>{SCHED_WD[d]}</button>
                  {/each}
                </div>
              {/if}
            {/if}
          </div>

          {#if schedFormErr}<div class="sched-err">⚠ {schedFormErr}</div>{/if}

          <div class="sched-modal-ops">
            <button class="btn btn-secondary" onclick={closeSchedEditor}>取消</button>
            <button class="btn btn-primary" disabled={schedSaving} onclick={saveSched}>{schedSaving ? "保存中…" : "保存"}</button>
          </div>
        </div>
      </div>
    {/if}

  {/if}

  </div><!-- /mgr-content -->
  </div><!-- /mgr-body -->

  <!-- X 关闭确认弹窗 (老板 8/25 12:33+ 拍板: 最小化/退出 + 记住选择) -->
  {#if closeDialog}
    <div class="close-overlay">
      <div class="close-dialog">
        <div class="close-title">关闭微客AI助手</div>
        <div class="close-text">选择最小化后,程序将继续在后台识别消息;选择退出将完全关闭程序。</div>
        <label class="close-remember">
          <input type="checkbox" bind:checked={closeRemember} />
          记住我的选择(下次不再询问)
        </label>
        <div class="close-actions">
          <button class="btn btn-secondary close-btn" onclick={() => chooseClose("minimize")}>最小化</button>
          <button class="btn btn-danger close-btn" onclick={() => chooseClose("exit")}>退出</button>
        </div>
      </div>
    </div>
  {/if}

  <!-- v5.9.10 (老板 9/18 拍板: 取消自动弹出微信窗口, 改为强提醒)。
       微信被点 × 收进托盘后任务栏没有图标, AI 找不到窗口 → 这一条及之后的消息都不回。
       老板拍板: 不代替用户动窗口 (逆用户意图 + 非用户操作的窗口状态改变没必要),
       改为把话说到脸上 —— 用与「窗口太小」同一套强提醒样式。 -->
  {#if trayDialog}
    <div class="close-overlay" onclick={() => trayDialog = false}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()}>
        <div class="close-title">{trayReason === "login" ? "微信还没登录，暂时无法自动回复" : "找不到微信窗口，暂时无法自动回复"}</div>
        <div class="close-text" style="text-align:left;">
          {#if trayReason === "login"}
          微信停在<b>登录页</b>（登录页不占任务栏图标，AI 找不到可操作的窗口）。<br /><br />
          请在微信窗口里点<b>「进入微信」</b>（或用手机扫码登录）。<br /><br />
          登录完成后会自动继续回复，<b>不用重启软件</b>。
          {:else}
          微信被收进托盘了（任务栏上看不到微信图标）。<br /><br />
          请<b>点开微信窗口</b>，让它显示在桌面上（<b>不要点窗口右上角的 ×</b>，那个会把微信收进托盘）。<br /><br />
          微信窗口恢复后会自动继续回复，<b>不用重启软件</b>。
          {/if}
        </div>
        <div class="close-actions">
          <button class="btn btn-primary close-btn" onclick={() => trayDialog = false}>知道了</button>
        </div>
      </div>
    </div>
  {/if}
  {#if wcTrayDialog}
    <div class="close-overlay" onclick={() => wcTrayDialog = false}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()}>
        <div class="close-title">{wcTrayReason === "login" ? "企业微信还没登录，暂时无法自动回复" : "找不到企业微信窗口，暂时无法自动回复"}</div>
        <div class="close-text" style="text-align:left;">
          {#if wcTrayReason === "login"}
          企业微信停在<b>登录页</b>（登录页不占任务栏图标，本软件找不到可操作的窗口）。<br /><br />
          请在企业微信窗口里<b>扫码登录</b>。<br /><br />
          登录完成后会自动继续回复，<b>不用重启软件</b>。
          {:else}
          企业微信被收进托盘了（任务栏上看不到企业微信图标）。<br /><br />
          请<b>点开企业微信窗口</b>，让它显示在桌面上（<b>不要点窗口右上角的 ×</b>，那个会把企业微信收进托盘）。<br /><br />
          企业微信窗口恢复后会自动继续回复，<b>不用重启软件</b>。
          {/if}
        </div>
        <div class="close-actions">
          <button class="btn btn-primary close-btn" onclick={() => wcTrayDialog = false}>知道了</button>
        </div>
      </div>
    </div>
  {/if}

  <!-- v5.9.17 (9/20 下午微信渲染挂死事故): 聊天区持续零读 → 同款强提醒弹窗。
       9/20 实锤: 微信白屏十几轮, 消息铃一直响 AI 一直读空, 老板完全不知道微信坏了。
       恢复读到内容后后端推 wechat-render-ok, 弹窗与红条自动撤。 -->
  {#if renderDialog}
    <div class="close-overlay" onclick={() => renderDialog = false}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()}>
        <div class="close-title">微信聊天区疑似显示异常</div>
        <div class="close-text" style="text-align:left;">
          有新消息提示, 但 AI 连续几轮在聊天区**读不到任何内容**（画面疑似空白）。<br /><br />
          这通常是<b>微信自身显示卡住了</b> — 建议退出微信重新打开（任务栏右下角微信图标右键 → 退出微信）。<br /><br />
          微信恢复后会自动继续回复并撤下本提醒，<b>不用重启本软件</b>。
        </div>
        <div class="close-actions">
          <button class="btn btn-primary close-btn" onclick={() => renderDialog = false}>知道了</button>
        </div>
      </div>
    </div>
  {/if}

  <!-- v5.9.2 (老板 9/17 拍板): 微信窗口太小 → 强提醒弹窗。
       窗口小于 700x500 时程序无法识别聊天区, 整轮直接中止 (任何消息都不会回),
       必须让用户明确知道"现在没在工作", 而不是以为软件在正常等待。 -->
  {#if winTooSmallPopup}
    <div class="close-overlay" onclick={() => winTooSmallPopup = false}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()}>
        <div class="close-title">微信窗口太小，暂时无法自动回复</div>
        <div class="close-text" style="text-align:left;">
          请把<b>微信窗口拉大到至少 800 × 600</b>（要能看到左边的联系人列表），
          再把窗口左上角拖到屏幕内。<br /><br />
          在窗口够大之前，软件<b>不会回复任何消息</b>（因为看不清聊天内容，怕发错人）。
          拉大后会自动恢复，不用重启软件。
          {#if winTooSmallMsg}<br /><br /><span class="hint">当前检测：{winTooSmallMsg}</span>{/if}
        </div>
        <div class="close-actions">
          <button class="btn btn-primary close-btn" onclick={() => winTooSmallPopup = false}>知道了</button>
        </div>
      </div>
    </div>
  {/if}

  <!-- v5.9.1 (老板 9/17 要求): 开启语音回复前必须先告知计费规则 -->
  {#if voiceEnableConfirm}
    <div class="close-overlay">
      <div class="close-dialog">
        <div class="close-title">开启语音回复</div>
        <div class="close-text">
          语音回复每条按 <b>3 条额度</b> 计费（1 条语音 = 3 条文字回复）。<br />
          开启后 AI 回复将用所选音色自动发语音
          {#if (voiceProfile?.reply_mode || 'voice_for_voice') === 'voice_for_voice'}（客户发来语音时才回语音）{:else}（所有客户都会收到语音）{/if}。
        </div>
        <div class="close-actions">
          <button class="btn btn-secondary close-btn" onclick={() => voiceEnableConfirm = false}>再想想</button>
          <button class="btn btn-primary close-btn" onclick={confirmVoiceEnable}>知道了，开启</button>
        </div>
      </div>
    </div>
  {/if}

  <!-- v5.9.3 (老板 9/17 拍板): 拟人输入引擎说明窗 — 把"为什么要管理员"讲透再动手,
       客户不再被突如其来的 UAC 吓到; 不同意就用粘贴, 这里随时可补 -->
  {#if imeDlg}
    <div class="close-overlay" onclick={() => { if (!imeBusy) imeDlg = false; }}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()}>
        <div class="close-title">启用拟人输入引擎</div>
        <div class="close-text" style="text-align:left;">
          微客AI 用 <b>Windows 输入法同款系统通道</b>逐字敲出回复，和真人打字一模一样 —
          这是让微信把软件当成真人的<b>必要条件</b>，回复最稳、最自然。<br /><br />
          按 Windows 安全规定，任何输入法装进系统（包括微软自家的）都需要管理员确认<b>一次</b>。
          点「立即启用」后系统会弹一个确认框，请选「允许」：我们只向系统登记几项固定的输入法配置，
          <b>不执行任何额外程序、不读取您的任何资料、不联网</b>。确认一次，永久生效，之后不再打扰。<br /><br />
          若选「暂用逐字键入」，软件照常工作，回复改为逐字敲出、不写系统剪贴板 — 但逐字键入仍带系统输入注入标记，
          微信对其敏感度高于输入法通道。随时可回到这里补装。<br /><br />
          {#if imeNote}<span class="hint">{imeNote}</span>{/if}
        </div>
        <div class="close-actions">
          <button class="btn btn-secondary close-btn" disabled={imeBusy} onclick={() => imeDlg = false}>暂用逐字键入</button>
          <button class="btn btn-primary close-btn" disabled={imeBusy} onclick={enableIme}>
            {imeBusy ? "等待系统确认…" : "立即启用（推荐）"}
          </button>
        </div>
      </div>
    </div>
  {/if}

  <!-- v5.9.29 (老板 9/24 拍板 #3): 开始运行前的一次性补授权窗 (静默安装跳过的机会在这里补上) -->
  {#if imeGateDlg}
    <div class="close-overlay" onclick={() => { if (!imeGateBusy) gatePasteStart(); }}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()}>
        <div class="close-title">开始接消息前，最后一步：启用拟人输入（一次搞定，以后不再弹）</div>
        <div class="close-text" style="text-align:left;">
          检测到这台电脑<b>还没有完成系统授权</b> — 之前的安装是静默方式完成的，按 Windows 安全规定需要管理员确认的那一次被跳过了。<br /><br />
          点「授权并启动」后系统会弹一个确认框，请选<b>「允许」</b>：我们只向系统登记几项固定的输入法配置，
          <b>不执行任何额外程序、不读取您的任何资料、不联网</b>。确认一次，永久生效。<br /><br />
           暂不授权也能用：回复改用「逐字键入」发出，<b>不漏回</b>，也不写系统剪贴板；但微信对输入注入仍比输入法通道敏感。<br /><br />
          {#if imeGateMsg}<span class="hint">{imeGateMsg}</span>{/if}
        </div>
        <div class="close-actions">
          <button class="btn btn-secondary close-btn" disabled={imeGateBusy} onclick={gatePasteStart}>先用逐字键入启动</button>
          <button class="btn btn-primary close-btn" disabled={imeGateBusy} onclick={gateAuthorizeStart}>
            {imeGateBusy ? "等待系统确认…" : "授权并启动（推荐）"}
          </button>
        </div>
      </div>
    </div>
  {/if}

  <!-- v5.9.0 (老板 9/16 拍板): 「录制我的声音」弹窗 — 三路入口 -->
  {#if voiceDlg}
    <div class="close-overlay" onclick={closeVoiceDlg}>
      <div class="close-dialog voice-dlg" onclick={(e) => e.stopPropagation()}>
        <div class="close-title">录制我的声音</div>

        {#if voiceStage === "intro"}
          <div class="close-text" style="text-align:left;">
            录一段您平常说话的声音，AI 之后发的语音就用您的声音。
            <br /><span class="hint">在安静的房间里，用正常语速念完下面的文字即可。</span>
          </div>
          <div class="voice-mic-row">
            <span class="hint">麦克风</span>
            <select bind:value={voiceMic}>
              {#each voiceMics as m}
                <option value={m.name}>{m.name}{m.is_default ? "（系统默认）" : ""}</option>
              {/each}
            </select>
            <button class="btn btn-secondary btn-sm" onclick={rescanMics}>重新检测</button>
          </div>
          <div class="voice-script">您好，欢迎光临，请问有什么可以帮您？我们这款商品现在有现货，今天下单明天就能发货，支持七天无理由退换，质量方面您完全可以放心。如果您需要的话，我现在就可以帮您安排，一般两到三天就能送到。</div>
          {#if voiceNote}<div class="voice-err">{voiceNote}</div>{/if}
          <div class="close-actions">
            <button class="btn btn-primary close-btn" disabled={voiceBusy || !voiceMics.length} onclick={startVoiceRec}>开始录音</button>
            <button class="btn btn-secondary close-btn" disabled={voiceBusy} onclick={importVoiceFile}>已有录音？选择文件上传</button>
          </div>
          <div class="voice-alt">
            <div class="voice-alt-title">想在手机上录？</div>
            {#if !voiceQr}
              <div class="hint">用手机录通常比电脑麦克风更清楚。点下面生成二维码，用手机扫码录制，录完自动传回电脑。</div>
              <button class="btn btn-secondary btn-sm" disabled={voiceBusy} onclick={startVoiceQr}>扫码手机录制</button>
            {:else}
              <div style="display:flex;gap:12px;align-items:flex-start;">
                <img src={voiceQr.qr_data_uri} alt="二维码" width="132" height="132" style="border-radius:8px;" />
                <div style="flex:1;">
                  <div class="hint" style="margin-bottom:6px;">用手机<b>微信扫一扫</b>或相机扫码，在手机页面录完会自动传回。</div>
                  <div class="hint" style="margin-bottom:6px;">
                    {#if voiceQrState === "ready"}
                      <span style="color:var(--wx-green);font-weight:600;">✓ 手机录音已传回</span>
                    {:else if voiceQrState === "expired"}
                      <span style="color:#d64545;">二维码已过期，请重新生成</span>
                    {:else if voiceQrState === "error"}
                      <span style="color:#d64545;">{voiceQrError}</span>
                    {:else}
                      等待手机录音中…（二维码 15 分钟内有效）
                    {/if}
                  </div>
                  <button class="btn btn-secondary btn-sm" onclick={startVoiceQr}>重新生成二维码</button>
                </div>
              </div>
            {/if}
          </div>

        {:else if voiceStage === "recording"}
          <!-- 实时音量条 + 当场提示够不够 —— 这是"录到能用的素材"的关键 -->
          <div class="close-text" style="text-align:left;">照着下面的文字自然念完，不要停顿。</div>
          <div class="voice-script">您好，欢迎光临，请问有什么可以帮您？我们这款商品现在有现货，今天下单明天就能发货，支持七天无理由退换，质量方面您完全可以放心。如果您需要的话，我现在就可以帮您安排，一般两到三天就能送到。</div>
          <div class="voice-meter">
            <span class="hint">音量</span>
            <div class="voice-meter-track">
              <i style={'width:' + Math.round(voiceSt?.level_pct || 0) + '%; background:' + voiceLevelColor(voiceSt?.verdict)}></i>
            </div>
          </div>
          <div class="voice-live" style="color:{voiceLevelColor(voiceSt?.verdict)}">
            {voiceSt?.hint || "正在准备麦克风…"}
          </div>
          <div class="voice-count">
            {Math.floor(voiceSt?.secs || 0)} / {voiceSt?.target_secs || 25} 秒
            {#if (voiceSt?.secs || 0) >= (voiceSt?.target_secs || 25)}　<span style="color:var(--wx-green)">已足够，可以结束</span>{/if}
          </div>
          <div class="close-actions">
            <button class="btn btn-primary close-btn" disabled={voiceBusy} onclick={stopVoiceRec}>结束并保存</button>
            <button class="btn btn-secondary close-btn" onclick={cancelVoiceRec}>取消</button>
          </div>

        {:else if voiceStage === "result"}
          <div class="close-text" style="text-align:left;">
            {#if voiceQuality?.ok}
              <span style="color:var(--wx-green);font-weight:600;">✓ 录制成功</span>
            {:else}
              <span style="color:#d64545;font-weight:600;">△ 建议重录一次</span>
            {/if}
          </div>
          <div class="voice-report">
            <div class="voice-report-row"><span>声音时长</span><span>{voiceQuality?.secs ?? "—"} 秒</span></div>
            <div class="voice-report-row"><span>录音音量</span><span>{voiceQuality?.input_rms_dbfs ?? "—"} dB</span></div>
            <div class="voice-report-row"><span>已自动优化</span><span>响度 {voiceQuality?.gain_db > 0 ? "+" : ""}{voiceQuality?.gain_db ?? "—"} dB</span></div>
          </div>
          {#if !voiceQuality?.ok && voiceQuality?.reason}
            <div class="voice-err">{voiceQuality.reason}</div>
          {/if}
          {#if voiceQuality?.ok}
            <p class="hint" style="margin:6px 0 0;">录音已经过降噪与响度处理。</p>
            <div class="close-actions" style="margin-top:0;">
              <button class="btn btn-primary close-btn" disabled={voiceBusy} onclick={enrollVoice}>
                {voiceBusy ? "上传复刻中…" : "上传并生成我的声音"}
              </button>
            </div>
            {#if voiceProfile?.cloned_voice_id}
              <p class="hint" style="margin:0;color:var(--wx-green);">✓ 复刻完成！已自动选用「我的声音」，回到上一页可试听和测试。</p>
            {/if}
          {/if}
          <div class="close-actions">
            <button class="btn btn-secondary close-btn" onclick={() => { voiceStage = "intro"; voiceQuality = null; voiceNote = ""; }}>重录一次</button>
            <button class="btn btn-secondary close-btn" onclick={closeVoiceDlg}>完成</button>
          </div>
        {/if}
      </div>
    </div>
  {/if}

  <!-- v3.1 老板 8/28 拍"完整全部执行并检验": 联系人画像编辑弹窗 -->
  {#if profileEditing}
    {@const profileObj = profiles.find(p => p.chat_id === profileEditing) || {}}
    <div class="close-overlay" onclick={() => profileEditing = null}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()} style="max-width: 520px;">
        <div class="close-title">联系人画像 — {lineLabel(lineOf(profileEditing))}·{personName(profileEditing)}</div>
        <div class="close-text" style="text-align: left;">
          <!-- 9/20 手动挡: AI 画像可编辑 — 生成只出草稿填进编辑框, 保存才落盘; 不保存=不生效 -->
          <div class="profile-section-label">AI 画像 (可直接编辑, {profileObj.message_count || 0} 轮)</div>
          <!-- 9/21 老板实拍反馈"输入框太小": 嵌在 .close-text 里吃不到弹窗 flex 拉伸 → 显式撑满 -->
          <textarea bind:value={profileAiInput} rows="4" maxlength="300" style="width: 100%; box-sizing: border-box; resize: vertical;" placeholder="暂无 AI 画像。可手写, 或点下方「生成草稿」让 AI 根据最近聊天起草。"></textarea>
          <div style="display: flex; gap: 8px; margin-top: 8px;">
            <button class="btn btn-secondary btn-sm" disabled={profileGenerating} onclick={() => refreshProfileAi(profileEditing)}>{profileGenerating ? '生成中…' : '生成草稿'}</button>
            <button class="btn btn-primary btn-sm" onclick={saveProfileAi}>保存 AI 画像</button>
          </div>
        </div>
        <div class="profile-section-label" style="margin-top: 16px;">老板手动补充</div>
        <textarea bind:value={profileUserInput} rows="3" placeholder="如: 已下单未付款 / 关注外观颜色 / 复购客户 (清空后保存 = 删除该补充)"></textarea>
        <div class="close-actions" style="margin-top: 12px;">
          <button class="btn btn-primary" onclick={saveProfileUser}>保存补充</button>
          <button class="btn btn-secondary" onclick={() => profileEditing = null}>关闭</button>
        </div>
        {#if profileNote}<div class="note">{profileNote}</div>{/if}
      </div>
    </div>
  {/if}

  <!-- v3.1: 人设编辑器弹窗 -->
  {#if personaEditing}
    <div class="close-overlay" onclick={() => personaEditing = null}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()} style="width: min(860px, 94vw);">
        <div class="close-title">{personaEditing._copy ? '复制人设 (另存为自定义)' : '编辑自定义人设'}</div>
        <div style="display: flex; flex-direction: column; gap: 10px;">
          <input bind:value={personaEditing.name} placeholder="人设名称" />
          <!-- v5.6.0 (9/6 老板拍板): 身份 4 字段 — 姓名/性别/生日/籍贯, 被问到时按此答, 留空=不透露 -->
          <div class="identity-grid">
            <div class="identity-field">
              <label>姓名/称呼</label>
              <input bind:value={personaEditing.nickname} placeholder="如: 小薇 / 王哥" />
            </div>
            <div class="identity-field">
              <label>性别</label>
              <select bind:value={personaEditing.gender}>
                <option value="">不透露</option>
                <option value="女">女</option>
                <option value="男">男</option>
              </select>
            </div>
            <div class="identity-field">
              <label>生日</label>
              <input bind:value={personaEditing.birthday} placeholder="如: 3月15日" />
            </div>
            <div class="identity-field">
              <label>籍贯</label>
              <input bind:value={personaEditing.hometown} placeholder="如: 四川成都" />
            </div>
          </div>
          <div class="hint" style="margin: -4px 0 0;">客户问起时按上面设定回答；留空的项 AI 绝不编造，只说回头确认。没问不主动提。</div>
          <input bind:value={personaEditing.scene} placeholder="场景 (如: 销售 / 客服)" />
          <input bind:value={personaEditing.description} placeholder="一句话描述" />
          <textarea bind:value={personaEditing.system_prompt} rows="12" placeholder="系统提示词 (已预填通用客服底稿, 可自由修改)"></textarea>
          <!-- v5.14 (老板 8/31 16:56+ 拍板): 字数限制 5000 → 1000 -->
          <div class="hint" style:color={(personaEditing.system_prompt.length > 1000) ? 'var(--danger)' : 'var(--text-3)'}>
            {personaEditing.system_prompt.length}/1000 字 {(personaEditing.system_prompt.length > 1000) ? '⚠️ 超过限制, 无法保存' : ''}
          </div>
        </div>
        <div class="close-actions">
          <button class="btn btn-primary" onclick={savePersonaEditor} disabled={personaEditing.system_prompt.length > 1000}>保存</button>
          <button class="btn btn-secondary" onclick={() => personaEditing = null}>取消</button>
        </div>
        {#if personaEditing._applyPack}<div class="hint">保存后将自动应用为该方案的人设</div>{/if}
        {#if personaNote}<div class="note">{personaNote}</div>{/if}
      </div>
    </div>
  {/if}

  <!-- A19 方案卡: 人设弹层 (编辑此人设 / 换风格 / 恢复默认) -->
  {#if packPersonaDlg}
    <div class="close-overlay" onclick={() => packPersonaDlg = null}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()} style="width: min(680px, 90vw);">
        <div class="close-title">
          方案人设 — {packPersonaDlg.kind === "generic" ? "通用基础方案" : (kbPacks.find(p => p.industry === packPersonaDlg.industry)?.name || "")}
        </div>
        <div class="hint" style="margin-bottom: 8px;">
          当前人设: {personaName(planPersonaId(packPersonaDlg)) || "未设置"}
        </div>
        <!-- v5.6.1 (老板 9/7 ③): "看人设"并入此弹层 — 先看这个风格怎么说话, 再决定要不要换 -->
        {#if packPersonaExamples().length > 0}
          <div class="sub-title" style="margin: 2px 0 6px;">这个风格怎么说话 (示例)</div>
          <div style="max-height: 30vh; overflow-y: auto; margin-bottom: 10px;">
            {#each packPersonaExamples() as ex, i (i)}
              <div class="card" style="margin-bottom: 8px;">
                <div class="card-title" style="font-size: 13px;">
                  场景 {i + 1}: <span style="color: var(--accent);">{ex.scene}</span>
                </div>
                <div class="kb-q" style="margin-top: 6px;">客户问: {ex.q}</div>
                <div class="kb-a" style="margin-top: 4px;">AI 回: {ex.a}</div>
              </div>
            {/each}
          </div>
        {/if}
        <div class="row">
          <button class="btn btn-primary btn-sm" onclick={editDlgPersona}>编辑此人设</button>
          <button class="btn btn-secondary btn-sm" onclick={() => packPersonaDlg.picking = !packPersonaDlg.picking}>
            {packPersonaDlg.picking ? "收起列表" : "换个风格…"}
          </button>
          {#if packPersonaDlg.kind === "industry" && kbPackOverrides[packPersonaDlg.industry]}
            <button class="btn btn-secondary btn-sm" onclick={resetDlgPersona}>恢复包默认</button>
          {/if}
        </div>
        {#if packPersonaDlg.picking}
          <div style="max-height: 40vh; overflow-y: auto; margin-top: 10px;">
            <div class="sub-title">通用人设</div>
            {#each personas.filter(p => p.is_builtin && !p.id.startsWith("pack_")) as p (p.id)}
              <div class="kb-item">
                <div class="kb-q">{p.name}</div>
                <div class="kb-a">{p.scene}</div>
                <button class="btn btn-secondary btn-sm" onclick={() => pickDlgPersona(p.id)}>选这个</button>
              </div>
            {/each}
            <div class="sub-title" style="margin-top: 10px;">我的自定义</div>
            {#if personas.filter(p => !p.is_builtin && !p.id.startsWith("pack_")).length === 0}
              <div class="empty-sm">还没有自定义人设，可点下方按钮从底稿新建</div>
            {:else}
              {#each personas.filter(p => !p.is_builtin && !p.id.startsWith("pack_")) as p (p.id)}
                <div class="kb-item">
                  <div class="kb-q">{p.name}</div>
                  <div class="kb-a">{p.scene}</div>
                  <button class="btn btn-secondary btn-sm" onclick={() => pickDlgPersona(p.id)}>选这个</button>
                  <button class="btn btn-danger btn-sm" onclick={() => removeDlgCustom(p.id)}>删除</button>
                </div>
              {/each}
            {/if}
            <div class="row" style="margin-top: 8px;">
              <button class="btn btn-secondary btn-sm" onclick={newDlgCustom}>+ 新建自定义（带底稿，保存后自动应用）</button>
            </div>
          </div>
        {/if}
        <div class="hint" style="margin-top: 8px;">
          启用方案时话术与人设一并切换；换过的风格跟方案走（重启保留）。
        </div>
      </div>
    </div>
  {/if}

  <!-- v5.6.1 (老板 9/7 ③): "看人设"独立弹层已删, 示例并入"方案人设"弹层 (packPersonaDlg) -->

  <!-- v5.6.1 (老板 9/7 ②): 发送素材场景说明 — AI 按资料内容总结, 用户弹窗核实修改确认 -->
  <!-- 聊天 CSV 导入蒸馏 (两段式②): 填本人名字 → 选文件扫描 → 勾会话 → 蒸馏进核对向导 -->
  {#if csvDialog}
    <div class="close-overlay" onclick={() => { csvDialog = false; }}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()} style="width: min(640px, 92vw); max-height: 86vh; display: flex; flex-direction: column;">
        <div class="close-title">导入聊天记录 CSV (蒸馏成问答对)</div>
        <div class="hint" style="margin-bottom: 10px;">
          适用于导出工具生成的 CSV 聊天记录。AI 把「客户问 + 你答」提炼成问答对, 你逐条确认后进知识库。额度: 500 字 = 1 条。
        </div>
        <div class="row" style="align-items: center; gap: 8px;">
          <span style="white-space: nowrap; font-size: 13px;">我的名字:</span>
          <input
            class="rule-input"
            style="flex: 1;"
            bind:value={csvSelfNames}
            placeholder="你在微信里显示的名字, 多个用逗号隔开, 如: 李工,微客AI"
          />
        </div>
        <div class="row" style="margin-top: 8px;">
          <button class="btn btn-primary btn-sm" onclick={scanChatCsv} disabled={csvBusy}>
            {csvSessions.length ? "重新选文件扫描" : "选择 CSV 文件并扫描"}
          </button>
          {#if csvSrcPath}
            <span class="hint" style="margin: 0;">{csvSrcPath.split(/[\\/]/).pop()}</span>
          {/if}
        </div>
        {#if csvSessions.length > 0}
          <div style="overflow-y: auto; flex: 1; margin-top: 10px; padding-right: 6px;">
            {#each csvSessions as s (s.name)}
              <label class="card" style="display: flex; align-items: center; gap: 10px; margin-bottom: 8px; cursor: pointer;">
                <input
                  type="checkbox"
                  checked={csvSelected.includes(s.name)}
                  onchange={() => toggleCsvSession(s.name)}
                />
                <div style="flex: 1; min-width: 0;">
                  <div class="card-title" style="font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">{s.name}</div>
                  <div class="hint" style="margin: 2px 0 0;">
                    {s.msgs} 条文字 · {s.chars} 字 · 约 {s.qa_pairs} 组问答{!s.has_self ? " · 没有你的发言, 蒸不出问答" : ""}
                  </div>
                </div>
              </label>
            {/each}
          </div>
          <div class="row" style="justify-content: space-between; margin-top: 8px;">
            <div class="row" style="gap: 6px;">
              <button class="btn btn-sm" onclick={selectAllCsvSessions} disabled={csvBusy}>全选</button>
              <button class="btn btn-sm" onclick={clearCsvSessions} disabled={csvBusy || csvSelected.length === 0}>清空</button>
            </div>
            <span class="hint" style="margin: 0;">已选 {csvSelected.length} 个会话 · 预计消耗 {csvCostEstimate} 条额度</span>
            <button class="btn btn-primary btn-sm" onclick={startCsvDistill} disabled={csvBusy || csvSelected.length === 0}>
              {csvBusy ? "蒸馏中..." : "开始蒸馏"}
            </button>
          </div>
          <!-- 12-07 假死修复: 蒸馏进度条 (后端逐块 emit, 关窗不打断蒸馏, 重开弹窗进度仍在) -->
          {#if csvBusy && csvProgress && csvProgress.total > 0}
            <div class="learn-progress">
              <div class="learn-progress-text">
                正在蒸馏: 已处理 {csvProgress.done}/{csvProgress.total} 块
                {#if csvProgress.failed}(跳过失败 {csvProgress.failed} 块){/if}
                · 已提取 {csvProgress.staged} 组问答对
              </div>
              <div class="learn-bar"><i style="width:{Math.round((csvProgress.done / csvProgress.total) * 100)}%"></i></div>
              <div class="hint" style="margin: 6px 0 0;">窗口没有卡住 — 蒸馏跑在后台, 关掉本窗口不打断它, 期间可正常使用软件</div>
            </div>
          {/if}
        {/if}
        {#if csvNote}<div class="note" style="margin-top: 8px;">{csvNote}</div>{/if}
        <div class="row" style="justify-content: flex-end; margin-top: 8px;">
          <button class="btn btn-secondary btn-sm" onclick={() => (csvDialog = false)}>关闭</button>
        </div>
      </div>
    </div>
  {/if}

  {#if sendConfirmItems}
    <div class="close-overlay" onclick={() => (sendConfirmItems = null)}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()} style="width: min(640px, 92vw); max-height: 86vh; display: flex; flex-direction: column;">
        <div class="close-title">这是什么资料? 什么时候发给客户?</div>
        <div class="hint" style="margin-bottom: 10px;">
          AI 已按资料内容总结了"场景说明", 请核对或改成你自己的话 — 客户索要资料时, AI 按这句话判断该发哪份。
        </div>
        <div style="overflow-y: auto; flex: 1; padding-right: 6px;">
          {#each sendConfirmItems as row (row.source_ref)}
            <div class="card" style="margin-bottom: 10px;">
              <div class="card-title" style="font-size: 13px;">{row.filename}</div>
              {#if row.suggesting}
                <div class="hint" style="margin: 6px 0 0;">AI 总结中…</div>
              {:else}
                <input
                  class="rule-input"
                  style="width: 100%; margin-top: 6px;"
                  bind:value={row.desc}
                  placeholder="客户问什么时发这份, 如: 客户要公司介绍时发"
                />
              {/if}
            </div>
          {/each}
        </div>
        <div class="row" style="justify-content: flex-end; margin-top: 8px;">
          <button class="btn btn-secondary btn-sm" onclick={() => (sendConfirmItems = null)}>先不填</button>
          <button class="btn btn-primary btn-sm" onclick={saveSendConfirmAll} disabled={sendConfirmItems.some((r) => r.suggesting)}>保存全部</button>
        </div>
      </div>
    </div>
  {/if}

  <!-- 应用内确认弹窗 (老板 12-07: 原生 confirm 在本机构建不弹, hideLine 改走这里) -->
  {#if confirmBox}
    <div class="close-overlay" onclick={() => answerConfirm(false)}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()} style="width: min(440px, 92vw);">
        <div class="close-title">{confirmBox.title}</div>
        <div class="hint" style="margin: 4px 0 14px; line-height: 1.6;">{confirmBox.message}</div>
        <div class="row" style="justify-content: flex-end;">
          <button class="btn btn-secondary btn-sm" onclick={() => answerConfirm(false)}>取消</button>
          <button class="btn btn-primary btn-sm" onclick={() => answerConfirm(true)}>{confirmBox.okLabel}</button>
        </div>
      </div>
    </div>
  {/if}

  <!-- A21 方案话术编辑: 独立大弹窗 (与内容区同宽), 条目三行清晰布局, 不再嵌在页面里 -->
  {#if packEditor}
    <div class="close-overlay" onclick={() => packEditor = null}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()} style="width: min(920px, 94vw);">
        <div class="close-title">
          「{packEditor.name}」方案话术（知识库 · 方案预装，{packEditor.entries.length} 条）
        </div>
        <div class="row">
          <button class="btn btn-primary btn-sm" onclick={addPackEntry}>添加条目</button>
          <button class="btn btn-secondary btn-sm" onclick={() => packEditor = null}>收起</button>
          {#if packEditor.note}<span class="hint" style="margin: 0;">{packEditor.note}</span>{/if}
        </div>
        <div style="max-height: 60vh; overflow-y: auto; margin-top: 10px;">
          {#each packEditor.entries as e (e.q)}
            <div style="background: var(--card); border-radius: var(--radius-sm, 8px); padding: 10px 12px; margin-bottom: 8px;">
              <div style="font-weight: 500; font-size: 13px;">{e.q}</div>
              <div style="font-size: 13px; color: var(--text-2); margin-top: 4px; white-space: pre-wrap;">{e.a}</div>
              <div style="font-size: 11px; color: var(--text-3); margin-top: 4px;">关键词: {e.keywords.join("、")}</div>
              <div class="row" style="margin-top: 6px; margin-bottom: 0;">
                <button class="btn btn-secondary btn-sm" onclick={() => editPackEntry(e)}>编辑</button>
                <button class="btn btn-danger btn-sm" onclick={() => deletePackEntry(e.q)}>删除</button>
              </div>
            </div>
          {/each}

          <!-- v5.9.92: 方案挂载的业务知识库 (老板 12-10 拍板: 每个方案 = 人设 + 行业话术 + 业务知识库) -->
          <div style="margin-top: 14px; border-top: 1px solid var(--border, rgba(128,128,128,.2)); padding-top: 10px;">
            <div class="row" style="margin-bottom: 8px;">
              <strong style="font-size: 13px;">业务知识库（{packEditor.businessEntries.length} 条）</strong>
              <button class="btn btn-secondary btn-sm" onclick={addBizEntry}>添加</button>
              <button class="btn btn-secondary btn-sm" onclick={importBizKb}>导入 JSON</button>
              <button class="btn btn-secondary btn-sm" onclick={exportBizKb}>导出 JSON</button>
              <span class="hint" style="margin: 0;">启用该方案时生效；资料页"教 AI 一条知识"也默认存到这里</span>
            </div>
            {#if packEditor.businessEntries.length === 0}
              <div class="empty-sm" style="padding: 8px 0;">还没有业务知识 —— 客户问"{packEditor.name}相关的价格/规格/发货"之类专属问题时, 在这里加一条, AI 答得才专业</div>
            {:else}
              {#each packEditor.businessEntries as e (e.q)}
                <div style="background: var(--card); border-radius: var(--radius-sm, 8px); padding: 10px 12px; margin-bottom: 8px;">
                  <div style="font-weight: 500; font-size: 13px;">
                    {e.q}
                    {#if e.scope && e.scope !== "shared"}<span class="hint" style="margin-left: 6px;">[{e.scope === "weixin" ? "仅个微" : "仅企微"}]</span>{/if}
                  </div>
                  <div style="font-size: 13px; color: var(--text-2); margin-top: 4px; white-space: pre-wrap;">{e.a}</div>
                  <div class="row" style="margin-top: 6px; margin-bottom: 0;">
                    <button class="btn btn-secondary btn-sm" onclick={() => editBizEntry(e)}>编辑</button>
                    <button class="btn btn-danger btn-sm" onclick={() => deleteBizEntry(e.q)}>删除</button>
                  </div>
                </div>
              {/each}
            {/if}
          </div>
        </div>
        <p class="hint" style="margin: 10px 0 0;">
          上方是方案预装话术（方案文件自带, 修改前自动备份 .kwbak）；下方业务知识库是你为这个方案积累的本行专属问答（单独文件存放, 可导入导出, 换方案不影响其他方案的知识）。你手写的通用知识库优先级更高。
        </p>
      </div>
    </div>
  {/if}

  <!-- 帮助弹窗 (完整版: 8 章节小白用户说明) -->
  {#if showHelp}
    <div class="help-overlay" onclick={() => showHelp = false}>
      <div class="help-dialog" onclick={(e) => e.stopPropagation()}>
        <div class="help-header">
          <div class="help-title">微客AI助手 - 使用帮助</div>
          <button class="help-close" onclick={() => showHelp = false} aria-label="关闭">×</button>
        </div>
        <div class="help-body">
          <p class="help-lead">这是一份给小白用户的完整使用说明,所有功能都能在这里找到。</p>

          <!-- 一、这是什么软件 -->
          <h3 class="help-h2">一、这是什么软件</h3>
          <p>微客AI助手是一款<strong>微信消息自动回复工具</strong>,一个软件同时看管<strong>两个入口</strong>:</p>
          <ul>
            <li><strong>个人微信</strong> —— 好友、客户发来的消息自动接待</li>
            <li><strong>企业微信</strong> —— 加了你企业微信的客户消息同样自动接待(专业版 / 畅享版功能)</li>
          </ul>
          <p>它会一直帮你在电脑上看管这两个微信的消息:</p>
          <ul>
            <li>收到指定联系人的消息后,<strong>自动调用人工智能</strong>思考回复内容,然后<strong>自动发送</strong>给对方</li>
            <li>不在名单里的联系人,会自动跳过,<strong>大幅降低误发风险</strong></li>
            <li>两边<strong>共用同一份名单、知识库和套餐额度</strong> —— 学一次,两边都会;买一次,两边都用</li>
          </ul>
          <p>适合做客服、销售、微商、个人助理等需要自动回复消息的场景。</p>

          <hr class="help-hr" />

          <!-- 二、重要安全说明(必读) -->
          <h3 class="help-h2">二、重要安全说明(必读)</h3>
          <p class="help-warn">请您先认真阅读这一章,这是关于软件安全和合规的重要说明。</p>

          <h4 class="help-h3">软件定位</h4>
          <p>微客AI助手是一款 <strong>AI 辅助工具</strong>,用于帮您<strong>提高工作效率</strong>。它<strong>不会</strong>替代您的判断,<strong>不会</strong>做任何您不希望的事情。</p>

          <h4 class="help-h3">必须经过您的授权</h4>
          <p>本软件<strong>必须在您主动授权之后才能使用</strong>:</p>
          <ul>
            <li>第一次打开软件时,需要您<strong>登录账号</strong>(用手机号和密码)</li>
            <li>登录之后,<strong>您必须主动点击"全部开始"(或单张卡片上的"开始接消息")</strong>,软件才会开始工作</li>
            <li><strong>不点击开始,软件不会读取微信内容,也不会操作微信</strong></li>
            <li>您可以随时点击"全部暂停"(或"先歇会儿")让软件立即停止工作</li>
          </ul>
          <p>整个过程<strong>完全由您掌控</strong>,没有您的同意,软件什么都不会做。</p>

          <h4 class="help-h3">工作原理</h4>
          <p>本软件是这样工作的:</p>
          <ol>
            <li><strong>读取微信窗口里显示的内容</strong> —— 使用系统提供的标准界面读取能力</li>
            <li><strong>通过系统标准的界面消息通道操作微信窗口</strong> —— 不占用您的鼠标,您照常做自己的事</li>
            <li><strong>用人工智能分析聊天内容</strong> —— 识别聊天窗口里的消息,自动生成回复内容</li>
            <li><strong>自动发送给客户</strong> —— 把回复内容逐字输入到微信聊天框并发送,节奏接近真人打字</li>
          </ol>

          <h4 class="help-h3">合规设计说明</h4>
          <p>本软件<strong>遵守以下设计原则</strong>:</p>
          <ul>
            <li><strong>不修改任何软件</strong> —— 不修改微信、不修改操作系统、不修改其他任何程序</li>
            <li><strong>不破解任何协议</strong> —— 不破解微信协议、不读取您的微信账号密码</li>
            <li><strong>不干扰任何程序</strong> —— 不改动微信本体,也不干扰其他程序运行</li>
            <li><strong>不抢您的鼠标键盘</strong> —— 软件通过系统标准的界面消息通道操作微信窗口,打字逐字输入、节奏拟人,您仍可正常使用电脑</li>
            <li><strong>您随时可以停止</strong> —— 任何时候点"全部暂停"或"先歇会儿",软件就立刻停止</li>
          </ul>
          <p>本软件<strong>不涉及破解、协议模拟等操作</strong>,所有功能都基于<strong>系统标准的公开界面能力</strong>实现。</p>

          <h4 class="help-h3">关于"微客 AI 输入"输入法</h4>
          <p>安装后,您可能会在电脑右下角的输入法列表里看到一个叫 <strong>"微客 AI 输入"</strong> 的输入法。这是微客AI助手<strong>自带的官方组件</strong>,不是病毒,也不是来路不明的软件,看到它请放心。</p>
          <ul>
            <li><strong>它是干什么的?</strong> 自动回复时,软件需要把回复文字"打"进微信聊天框。"微客 AI 输入"就是软件专用的<strong>自动打字通道</strong>,让文字输入效果更接近真人打字,又快又稳。</li>
            <li><strong>它安全吗?</strong> 它<strong>只在这台电脑内部工作</strong>:只接收微客AI助手的指令,把指定文字送进聊天框。<strong>不连接网络、不记录键盘按键、不收集任何信息</strong>。</li>
            <li><strong>平时会打扰我吗?</strong> 不会。它平时完全静默,只在软件发送自动回复的一瞬间短暂工作,不会弹窗、不会抢您的键盘。您平时打字<strong>继续用自己习惯的输入法</strong>就行。</li>
            <li><strong>能删除它吗?</strong> 强烈建议<strong>不要删除、不要停用</strong>。删掉或被其他软件停用后, 自动回复会退回"复制粘贴"方式打字 — 微信对粘贴类自动化更敏感, 存在被判定为机器操作、进而限制功能的风险。万一删了也不慌: 回到软件主界面点「一键启用」, 软件会自动把打字通道恢复到位。</li>
          </ul>

          <hr class="help-hr" />

          <!-- 三、怎么开始使用 -->
          <h3 class="help-h2">三、怎么开始使用(快速上手)</h3>
          <p>按顺序完成下面几步就能开始使用:</p>
          <ol>
            <li><strong>下载并安装软件</strong>(找卖家或官网下载)</li>
            <li><strong>注册一个账号</strong>(手机号 + 验证码, 需勾选同意《用户协议》和《隐私政策》)</li>
            <li><strong>登录账号</strong>(用刚才注册的手机号和密码登录)</li>
            <li><strong>打开微信并登录</strong>(微信要保持登录状态; 要回企业微信消息的, 同样打开企业微信并登录)</li>
            <li><strong>选一个行业方案</strong>(在"资料"页选择您的行业, 话术和人设一键换好; 没有合适行业就用"通用基础方案")</li>
            <li><strong>设置"AI 回谁"</strong>(在"名单"页的「自动回复」标签添加要 AI 接待的客户名字, 要和微信里显示的一致; 保持顶部"<strong>只回名单里的人</strong>"开着 —— 没设置的人一律不回, 防止误回无关的人。也可以在"联系人"页直接给某个人点亮「自动回」; 名单两边通用)</li>
            <li><strong>点顶部"全部开始"</strong>(回到"主页", 点顶部的总开关; 也可以只在"个人微信"/"企业微信"卡片上单独开始某一边)</li>
          </ol>
          <p>完成后,你就可以不管它了。软件会在后台安静运行,有人发消息过来就自动回复。</p>

          <hr class="help-hr" />

          <!-- 四、登录和注册 -->
          <h3 class="help-h2">四、登录和注册</h3>
          <h4 class="help-h3">注册新账号(第一次使用)</h4>
          <ol>
            <li>在登录页面点击"立即注册"</li>
            <li>输入手机号</li>
            <li>点击"获取验证码",收到短信后输入 6 位验证码</li>
            <li>设置一个密码(至少 6 位,必须同时包含字母和数字)</li>
            <li><strong>勾选同意《用户协议》和《隐私政策》</strong>(点文字可查看全文)</li>
            <li>点击"注册"</li>
          </ol>
          <h4 class="help-h3">登录</h4>
          <ol>
            <li>输入手机号</li>
            <li>输入密码</li>
            <li>(可选)勾选"记住账号和密码",30 天内打开软件不用再输</li>
            <li>点击"登录"</li>
          </ol>
          <h4 class="help-h3">忘记密码</h4>
          <p>如果忘记密码,联系软件卖家或客服重置。</p>

          <hr class="help-hr" />

          <!-- 五、核心概念 (A23 重写) -->
          <h3 class="help-h2">五、先懂两个词: 方案与知识库</h3>
          <p>整个软件只需要理解两个概念,其余都是它们的细节:</p>
          <h4 class="help-h3">方案 = AI 是谁</h4>
          <ul>
            <li>"资料"页顶部有 <strong>7 张方案卡</strong>: 1 张"通用基础方案" + 6 张行业方案(电商零售/本地门店/上门服务/批发 B2B/教育培训/人力资源)</li>
            <li>每个方案 = <strong>行业话术 + 专属说话风格(人设)</strong>, 点"启用"一键整套切换</li>
            <li>方案卡上的 <strong>"人设 ▾"</strong>: 编辑当前说话风格 / 换个风格 / 恢复默认。换过的风格跟方案走,重启保留</li>
            <li>方案卡上的 <strong>"条目管理"</strong>: 查看/修改/增删这个方案自带的话术,改完立即生效</li>
          </ul>
          <h4 class="help-h3">知识库 = AI 的记忆</h4>
          <ul>
            <li>AI 回复时<strong>永远参考知识库</strong>,再用自己的口吻组织成自然的话发给客户(不会生硬照搬)</li>
            <li>知识库有 4 个来源,优先级从高到低:
              <ol>
                <li><strong>你手写的</strong> —— 资料页"教 AI 一条知识"</li>
                <li><strong>它学到的</strong> —— 资料页"学习资料"上传、"AI 建议"点采纳</li>
                <li><strong>方案预装的</strong> —— 行业方案自带话术(可编辑)</li>
                <li><strong>通用基础</strong> —— 软件自带通用话术</li>
              </ol>
            </li>
            <li>你手写的永远排在最前——想改 AI 的回答,手写一条最有效</li>
          </ul>
          <h4 class="help-h3">AI 建议 = 知识库自动成长</h4>
          <ul>
            <li>客户问了、知识库没答上的问题,会自动攒在资料页"AI 建议"里</li>
            <li>点"采纳",AI 会把这条回复收进知识库,下次同样的问题就能答上</li>
          </ul>
          <h4 class="help-h3">两个微信,一套大脑</h4>
          <ul>
            <li>个人微信和企业微信是<strong>同一个 AI 在接待</strong>:同一份方案、同一个知识库、同一套名单、同一个套餐额度池</li>
            <li>教它的知识、攒的画像、设的名单,<strong>两边都生效</strong>,不用重复设置</li>
            <li>额度按实际回复扣,<strong>两边合在一起算</strong>,不是各买一份</li>
          </ul>

          <!-- 六、各页面说明 -->
          <h3 class="help-h2">六、各页面说明</h3>
          <p>左侧栏切换页面,点"主页"按钮随时回来。下面挨个介绍。</p>

          <h4 class="help-h3">1. 主页(打开软件默认进入的页面)</h4>
          <p><strong>作用</strong>:控制软件的启动和停止,查看实时运行情况。</p>
          <p><strong>能看到什么</strong>:</p>
          <ul>
            <li><strong>顶部一行</strong>:软件状态(如"运行中 · 等待新消息"、"已停止 — 点「开始接消息」让 AI 上岗"、"套餐已到期"等)、当前套餐与剩余条数(如"专业版 · 剩 8213 条",点开看详情)、<strong>总开关</strong>("全部开始 / 全部暂停"一键控制两边)、窗口顶置按钮</li>
            <li><strong>两张监控卡</strong>:「个人微信」「企业微信」各一张,右上角小徽章显示各自状态(监控中 / 等窗口打开 / 未监控);企业微信需专业版或畅享版,标准版卡片显示"升级解锁"</li>
            <li><strong>今日统计</strong>:今日回复(每回复 1 条扣 1 条额度)、今日挡下(名单外/群聊/重复消息自动不答,不扣额度)、平均速度(AI 生成一条回复用时)</li>
          </ul>
          <p><strong>能做什么</strong>:</p>
          <ul>
            <li><strong>全部开始 / 全部暂停</strong>(顶部总开关):一键同时启停两边监控</li>
            <li><strong>开始接消息 / 先歇会儿</strong>(各张卡片上):只启停那一边</li>
            <li><strong>立即回复</strong>:不等待,马上强制触发一次该边的自动回复</li>
          </ul>
          <p><strong>消息处理记录</strong>:主页下方滚动显示当天每一轮的处理结果(已回复 / 跳过 / 失败 + 原因),每条带"个微 / 企微"来源标签,谁回了什么一目了然;被拦下的人,记录下方直接有按钮给您点;AI 的回答可以直接改,改完可存入知识库。</p>

          <h4 class="help-h3">2. 规则</h4>
          <p><strong>作用</strong>:自定义哪些消息要自动回复、什么时间段才回复。</p>
          <p><strong>关键词触发</strong>:</p>
          <ul>
            <li>打开开关后,只要对方消息<strong>包含</strong>你设置的关键词,就<strong>立刻用你设置的回复</strong>回复(不走人工智能思考,直接发)</li>
            <li>适合固定话术(比如"亲,详情请加微信 xxx")</li>
            <li>添加方式:在输入框输入关键词 + 回复内容,点"添加"</li>
          </ul>
          <p><strong>工作时段</strong>:</p>
          <ul>
            <li>打开后,只在指定时间段自动回复(比如 9:00 - 22:00)</li>
            <li>其他时间段<strong>不回复</strong>(避免深夜打扰别人)</li>
          </ul>
          <p><strong>回复节奏</strong>:</p>
          <ul>
            <li><strong>快速响应</strong>(默认):收到消息尽快回复,适合客服、抢单场景</li>
            <li><strong>从容自然</strong>:按真人打字的节奏稍作停顿再回复,更像自然聊天</li>
            <li>点一下即保存;切换到别的页面再回来,仍显示当前选中的那一挡</li>
          </ul>
          <p><strong>快递查询自动回复</strong>(专业版 / 畅享版可用):</p>
          <ul>
            <li>打开后,客户发来运单号,软件自动查物流轨迹并回复最新状态,无需手动查询</li>
          </ul>
          <p>说明:"只回名单里的人"这类回复范围开关不在本页,在<strong>"名单"页顶部</strong>(见下文第 4 节)。</p>

          <h4 class="help-h3">3. 资料(方案 + 知识库 + 素材)</h4>
          <p><strong>作用</strong>: 选择行业方案、管理知识库、上传学习资料——这是最重要的页面。页面顶部是<strong>方案卡</strong>,下面分三个标签:</p>
          <ul>
            <li><strong>行业套包(方案卡)</strong>: 页面上部 7 张卡(通用基础 + 电商/门店/上门/批发/教培/人力资源)。启用/切换方案(话术+人设一起换); "条目管理"编辑方案自带话术; "人设 ▾"调整说话风格</li>
            <li><strong>标签「知识库」</strong>: <em>教 AI 一条知识</em>(手写"问题 + 答案",优先级最高)、<em>AI 建议</em>(客户问过、知识库没答上的问题攒在这里,点"采纳"自动入库)、<em>知识库 · 我教它的</em>列表(标"手写"=你写的, 标"学到"=AI 学的; 方案预装的在方案卡"条目管理"里看)</li>
            <li><strong>标签「学习资料」</strong>: 点"上传学习素材",选图片/文档/表格等文件,等几秒显示"已学习 X 个"即成功——AI 会把资料拆成一条条知识,回复时引用。学到的内容会出现在"知识库"标签的列表里。每学 1 份消耗若干条消息额度(以页面显示为准),用完可买加油包或升级套餐。删除:点素材卡片上的"删除"</li>
            <li><strong>导入聊天记录(聊天 CSV)</strong>: 有和客户的聊天记录导出文件(CSV)时,点"导入聊天 CSV",填好自己的名字、选文件、勾选要学的会话,AI 会把"客户问 + 您答"整理成一条条问答知识,<strong>逐条给您确认后</strong>才进知识库。提炼在后台进行、不会卡住窗口,中途关掉窗口也不打断;会话默认不勾选,按需勾选避免多扣额度。每 500 字约扣 1 条额度(以页面显示为准);提炼时选中的聊天内容会加密发送给 AI 代理服务,仅用于生成问答对</li>
            <li><strong>标签「发送素材」</strong>: 存放您<strong>准备发给客户的文件</strong>(价目表、产品图、说明书)。登记后,AI 判断客户确实需要时会主动把这份文件发出去;也可以在确认弹窗里核实改名。此标签的文件<strong>不参与学习</strong>,不会被 AI 当成知识引用</li>
          </ul>

          <h4 class="help-h3">4. 名单(自动回复 / 不回复 / 群内@才回)</h4>
          <p><strong>作用</strong>: 决定"谁的消息回、谁的不回"。每个人只有三种状态: 自动回 / 不回复 / 没设置。页面顶部的<strong>"只回名单里的人"</strong>决定"没设置的人"怎么处理: 开着 = 没设置的都不回(<strong>建议保持开启</strong>,避免误回无关的人);关掉 = 没设置的也回。下面分三个标签:</p>
          <ul>
            <li><strong>标签「自动回复」</strong>: 要让 AI 接待的人。刚装好时是<strong>空的</strong>——把要接待的联系人加进来:输入名字(要和微信里显示的<strong>一致</strong>)→ 点"加上这个人"即生效, 不用再点保存;不想回了点"移出"。<b>更省事的办法</b>: 到"联系人"页直接给某个人点亮「自动回」</li>
            <li><strong>标签「不回复」</strong>: 这里的人<strong>永远不回</strong>(优先级最高,哪怕同时也在自动回复里)。适合竞争对手、骚扰账号</li>
            <li><strong>标签「群内@才回」</strong>: 设置<strong>您的群昵称</strong>——在群里被 @ 到这个昵称时,AI 才会接话;不@ 就不插嘴</li>
          </ul>

          <h4 class="help-h3">5. 联系人(客户画像)</h4>
          <p><strong>作用</strong>: 软件会自动为聊过的客户生成简短画像(聊过什么、办完什么),帮您回忆上下文;也可以手动修改备注。聊得越多画像越新。</p>

          <h4 class="help-h3">6. 定时发送(到点自动发消息)</h4>
          <p><strong>作用</strong>: 不用你盯时间,到点自动把固定内容发给指定的人 —— 老客户回访、每天早安、每周活动通知都能设。</p>
          <p><strong>怎么建任务</strong>:点"新建定时任务",填三样就够:</p>
          <ul>
            <li><strong>发给谁</strong>:从名单里点选,可以多选;只有"自动回复名单"或"定时发送名单"里的人才能被选中,防止误发给无关的人</li>
            <li><strong>发什么</strong>:可以填多条 —— 多条会按顺序<strong>轮换</strong>着发(今天发第 1 条,明天发第 2 条,发完从头来),回访话术不重样</li>
            <li><strong>什么时候发</strong>:单次(指定日期时间发一次) / 每天(几点) / 每周(选几天几点)</li>
          </ul>
          <p><strong>看得懂的列表</strong>:每个任务显示"<strong>X 小时后</strong>"倒计时、下次要发哪条内容、上次发成功没有;到点时如果软件没在运行或微信掉线,这次会标"<strong>已错过·不补发</strong>",不会半夜突然补一条打扰人。</p>
          <p><strong>先验证再上岗</strong>:任务卡上有"<strong>试发</strong>"按钮,点一下会把内容先发到微信的"文件传输助手"(你自己的传输小窗口),确认格式没问题再启用,<strong>不打扰客户</strong>。</p>
          <p><strong>运行记录</strong>:页面下方记录每次发送的结果(成功/失败/原因),出问题把对应行拍给技术支持即可。</p>
          <p><strong>注意</strong>:定时发送同样消耗套餐额度;电脑需开机、软件在运行、微信保持登录,任务才会准点执行。</p>

          <h4 class="help-h3">7. 购买套餐</h4>
          <p><strong>作用</strong>:购买或续费软件使用时长。</p>
          <p><strong>怎么买</strong>:</p>
          <ol>
            <li>选择套餐(月卡 / 年卡)</li>
            <li>点"立即购买"</li>
            <li>用微信扫描弹出的二维码付款</li>
            <li>付款成功后套餐自动激活</li>
          </ol>
          <p><strong>套餐价格</strong>和时长以"购买套餐"页面显示为准。</p>
          <p><strong>重要提示</strong>:</p>
          <ul>
            <li>四档套餐:<strong>免费版</strong>(注册即用 · 永久免费 · 每天 20 条)、<strong>标准版</strong>(2,000 条/月)、<strong>专业版</strong>(6,000 条/月,含语音回复/快递查询/天气/企业微信)、<strong>畅享版</strong>(2 万条/月;含专业版全部功能)</li>
            <li>每档都可以按月 / 按年购买,<strong>年付更优惠</strong>(一律 = 月价×10)</li>
            <li>套餐含每月回复条数,<strong>额度用完即停止自动回复</strong>;买"加油包"(¥19.9/500 条,永久有效)或升级套餐立即恢复,次月额度刷新后也会自动继续</li>
            <li>按每条 AI 成功生成的回复计 1 条, 手动回复与关键词固定回复不计</li>
            <li>详细规则见下面的"<strong>套餐说明</strong>"章节</li>
          </ul>

          <h4 class="help-h3">8. 设置</h4>
          <p><strong>作用</strong>:调整软件的各种参数。</p>
          <p><strong>主题</strong>:</p>
          <ul>
            <li><strong>亮</strong>:白底,适合白天</li>
            <li><strong>暗</strong>:黑底,适合晚上保护眼睛</li>
            <li><strong>跟随</strong>:跟随系统设置自动切换</li>
          </ul>
          <p>提示:群聊昵称的设置不在本页,在<strong>"名单"页的「群内@才回」标签</strong>里(见上文第 4 节)。</p>
          <p><strong>接待模式</strong>:</p>
          <ul>
            <li><strong>全托管</strong>:AI 自动发送回复,遇退赔/投诉/拿不准也不停答让位或弹窗</li>
            <li><strong>人机协作</strong>(默认):AI 自动发送回复,遇退赔/投诉/拿不准自动停答 3 分钟并弹窗通知你接手</li>
            <li><strong>人工草稿</strong>:AI 把回复打进当前微信输入框、不按回车,由你过目后按回车发出(资料/语音仍自动发)</li>
          </ul>
          <p><strong>语音回复</strong>(专业版/畅享版专属):</p>
          <ul>
            <li>开启后,人工智能的回复会用<strong>语音消息</strong>发给客户(更像真人接待)</li>
            <li><strong>音色</strong>:8 种内置音色任选;也可以点"录制我的声音",用您自己的声音接待</li>
            <li><strong>语音回复时机</strong>:"客户发语音时"=对方发语音才回语音,文字消息仍回文字(默认);"所有回复"=每条回复都用语音</li>
            <li><strong>计费</strong>:1 条语音按 3 条额度计</li>
            <li><strong>虚拟声卡</strong>:语音回复需要虚拟声卡 VB-CABLE。软件已随包带好时,点"<strong>一键安装语音声卡</strong>"即可(中途 Windows 会请您确认一次管理员权限,点"是"就行),装完点"<strong>重新检测</strong>";个别电脑需要重启一次电脑才生效</li>
          </ul>
          <p><strong>天气查询</strong>(专业版/畅享版专属):</p>
          <ul>
            <li>在"所在城市"里填入您的店铺城市, 客户聊到天气、冷暖、下雨、要不要带伞这类话题时, AI 会结合当地实时天气自然接话</li>
            <li>城市<strong>留空 = 这个功能关闭</strong>, 完全不影响其他任何功能; 填错了随时改, 改完立即生效</li>
          </ul>
          <p><strong>软件更新</strong>:</p>
          <ul>
            <li>软件启动时会自动检查有没有新版本,也可以在这里点"检查更新"手动检查</li>
            <li>发现新版本后点"<strong>立即更新</strong>",软件会自动下载并安装,装好后自动重新打开,<strong>知识库、素材、名单都保留</strong>;暂时不想更新就点"下次提醒"</li>
          </ul>
          <p><strong>帮助</strong>:</p>
          <ul>
            <li>就是你现在看到的这个页面(页底有当前版本号)</li>
          </ul>
          <p><strong>问题反馈</strong>:</p>
          <ul>
            <li>遇到异常,点"收集日志"(自动打包运行日志等信息到一个文件夹)再点"写邮件反馈",发到技术支持邮箱 22109906@qq.com</li>
          </ul>
          <p><strong>用户协议与隐私政策</strong>:</p>
          <ul>
            <li>设置页可随时查看全文</li>
          </ul>

          <h4 class="help-h3">9. 关闭软件</h4>
          <ul>
            <li>点窗口右上角的 <strong>×</strong></li>
            <li>弹出选择:"最小化"或"退出"
              <ul>
                <li><strong>最小化</strong>:软件继续在后台运行,听消息</li>
                <li><strong>退出</strong>:完全关闭软件,不接收消息</li>
              </ul>
            </li>
            <li>勾选"记住我的选择"后,下次点 × 就直接执行,不再询问</li>
          </ul>

          <hr class="help-hr" />

          <!-- 七、套餐说明 -->
          <h3 class="help-h2">七、套餐说明</h3>
          <p><strong>四档套餐</strong>:</p>
          <ul>
            <li><strong>免费版</strong>:注册即用 · 永久免费 · 每天 20 条</li>
            <li><strong>标准版</strong>:2,000 条/月</li>
            <li><strong>专业版</strong>:6,000 条/月,含语音回复、快递查询、天气查询、<strong>企业微信自动回复</strong></li>
            <li><strong>畅享版</strong>:2 万条/月,含专业版全部功能</li>
          </ul>
          <p>每档都可按月 / 按年购买,<strong>年付更优惠</strong>(一律 = 月价×10)。具体价格看"购买套餐"页面。</p>
          <p><strong>条数怎么算</strong>:</p>
          <ul>
            <li>按 <strong>每条 AI 成功生成的回复</strong>计 1 条, 手动回复与关键词固定回复不计</li>
            <li>套餐额度<strong>按月一次性全额释放</strong>:例如标准版 2,000 条/月,从激活日起每月同日刷新 (12-02 起已取消"每 7 天放一批"的周额度)</li>
            <li><strong>条数用完即停止自动回复</strong> —— 买加油包或升级套餐立即恢复;什么都不买的话,次月额度刷新后自动继续</li>
            <li>着急用可以买<strong>加油包</strong>(¥19.9 / 500 条,一次最多买 99 包):直接加额度,<strong>永久有效 · 没用完不会清零</strong> —— 一直留到用完为止</li>
          </ul>
          <p><strong>资料学习</strong>(上传图片/文档让 AI 学):每学 1 份消耗若干条消息额度(以软件页面显示的条数为准),与 AI 回复共用同一个额度池。</p>
          <p><strong>推荐有礼</strong>:朋友用你的推荐码注册成功,你俩各得 500 条回复额度,有效期 1 个月 (软件「账号」页查看)。</p>
          <p><strong>退款说明</strong>:购买后 7 天内、且还没有产生任何 AI 回复的,可联系客服申请全额退款(以官网退款页说明为准)。</p>
          <p><strong>套餐状态</strong>:</p>
          <p>"账号"按钮上的小徽章显示当前套餐:</p>
          <ul>
            <li><strong>"已激活"</strong>或<strong>"已激活 · X 天后到期"</strong>:正常</li>
            <li><strong>"未激活"</strong>:没开通或已到期,<strong>自动回复会停止</strong>(不再回复客户;续费后立即自动恢复，无需重装)</li>
          </ul>

          <hr class="help-hr" />

          <!-- 八、常见问题 -->
          <h3 class="help-h2">八、常见问题</h3>

          <h4 class="help-h3">1. 软件显示"微信离线"怎么办?</h4>
          <ul>
            <li>检查微信是否打开了(企业微信那一边同理,检查企业微信是否开着)</li>
            <li>检查微信窗口是否被最小化</li>
            <li>把微信窗口拉大(至少 <strong>800 × 600</strong> 像素),否则软件找不到聊天窗口</li>
          </ul>

          <h4 class="help-h3">2. 微信窗口太小,自动提示我拉大?</h4>
          <p>是的。如果您的微信窗口小于 800 × 600,软件识别不到聊天区域,会在主页提示您把窗口拉大。</p>

          <h4 class="help-h3">3. 对方收不到回复?</h4>
          <ul>
            <li>看主页事件流里有没有那人的"跳过"记录 —— 有则直接点下方「让它自动回」即可</li>
            <li>确认对方没被标成「不回复」(「联系人」页或"名单"页查)</li>
            <li>检查软件是否处于"开始接消息"状态</li>
            <li>检查套餐是否到期</li>
          </ul>

          <h4 class="help-h3">4. 怎么让回复更准确?</h4>
          <ul>
            <li>在"资料"页选择贴近您行业的<strong>方案</strong>(话术+人设一键到位)</li>
            <li>在资料页"学习资料"标签上传相关素材(产品介绍、常见问题等),让软件学习</li>
            <li>在资料页"教 AI 一条知识"手写高频问答(手写的优先级最高)</li>
            <li>在方案卡"人设 ▾"调整说话风格</li>
            <li>添加"关键词触发"规则,固定话术走快捷回复</li>
          </ul>

          <h4 class="help-h3">5. 软件会泄露我的聊天记录吗?</h4>
          <p>聊天记录、知识库都存在<strong>您的电脑本地</strong>,服务器不留存;学习资料仅在您主动上传时存入您自己的账号(只有您可见)。需要说明的是:当自动回复触发时,被回复的那条<strong>消息文本</strong>会经运营方的 AI 代理服务加密发送给大模型,仅用于生成回复(详见《隐私政策》,设置页可查看全文)。</p>

          <h4 class="help-h3">6. 软件会偷偷操作微信吗?</h4>
          <p><strong>不会</strong>。软件不会修改微信本体、不会干扰微信运行、不会读取您的微信账号密码。所有操作都走系统标准的界面消息通道,效果与您自己点击输入一致,而且不会抢走您的鼠标键盘。</p>

          <h4 class="help-h3">7. 重新打开软件后,为什么不再自动回复了?</h4>
          <p>为了安全,每次重新打开软件(包括重启电脑后)都需要您<strong>再点一次"开始接消息"</strong>,软件才会开始读消息、自动回复。<strong>这是设计如此,不是故障</strong>。</p>

          <h4 class="help-h3">8. 已经加了客户名字,为什么还是没自动回复?</h4>
          <ul>
            <li>最常见: 名字加错了地方 —— 只有"<strong>名单</strong>"页的「自动回复」标签、或"<strong>联系人</strong>"页点亮「自动回」才算数; 在"联系人"页编辑画像/备注<strong>不会</strong>让 AI 开始回复</li>
            <li>确认"名单"页顶部"<strong>只回名单里的人</strong>"开着时, 此人确实已点亮「自动回」(没点亮的人一律不回)</li>
            <li>确认名字和微信里显示的一致(多一个字少一个字都可能对不上, 建议直接复制微信里的备注名)</li>
            <li>确认软件处于"开始接消息"状态(见上一条)</li>
            <li>确认"工作时段"没有把当前时间排除在外</li>
            <li>确认套餐没有到期</li>
          </ul>

          <h4 class="help-h3">9. AI 回复为什么不带表情?</h4>
          <p>表情由 AI 根据语境自动判断使用,没有单独开关 —— 只在轻松闲聊时偶尔带 1 个,报价、投诉、售后等正式内容不会带。如果对方消息本身很简短(比如只发"在吗"),AI 也可能选择不带。不想带表情的联系人, 把他设为「不回复」或调整人设即可。</p>

          <h4 class="help-h3">10. 条数用完了会怎样?</h4>
          <p><strong>自动回复会停止</strong>,不会偷偷降级成别的模式 —— 主页顶部会提示"本月额度已用完"。买"加油包"(¥19.9 / 500 条,永久有效不清零)或升级套餐,付完立即恢复自动回复;什么都不买的话,次月额度刷新后也会自动继续。停止期间来的新消息不会自动回复,记得自己到微信里看一眼、手动回一下。</p>

          <h4 class="help-h3">11. 更新软件会丢数据吗?</h4>
          <p><strong>不会</strong>。知识库、聊天记录、素材、名单都保存在您电脑本地,自动更新或覆盖安装都会保留。</p>

          <h4 class="help-h3">12. 想用语音回复客户,怎么弄?</h4>
          <ul>
            <li>在设置页找到"<strong>语音回复</strong>",打开开关(专业版/畅享版可用)</li>
            <li>第一次用需要装"虚拟声卡"(VB-CABLE):软件会提示"<strong>一键安装语音声卡</strong>",点一下,中途点一次"是"就行,装完点"<strong>重新检测</strong>"</li>
            <li>选一个音色(或录自己的声音),点"<strong>试听</strong>"听效果,再点"<strong>测试一条</strong>"确认能发出去</li>
            <li>语音按 <strong>1 条扣 3 条额度</strong>计;默认"客户发语音时"才回语音,可在"语音回复时机"里改成"所有回复"</li>
          </ul>

          <h4 class="help-h3">13. 语音开关点不动 / 语音发不出去?</h4>
          <ul>
            <li>开关点不动 = 电脑上还没装虚拟声卡。在设置页"语音回复"卡里点"<strong>一键安装语音声卡</strong>",按提示点一次"是"</li>
            <li>装完点"<strong>重新检测</strong>";如果还是没认到,重启一次软件或电脑(个别系统装完声卡要重启才生效)</li>
            <li>如果软件没有"一键安装"按钮(安装包较旧),点"<strong>自己去装</strong>"到官网 vb-audio.com 下载安装,装好后回到软件点"重新检测"</li>
          </ul>

          <h4 class="help-h3">14. 能不能到点主动给客户发消息?</h4>
          <ul>
            <li>能。左侧栏"<strong>定时发送</strong>"页建任务:选发送对象 + 填内容(可多条轮换) + 定时间(单次/每天/每周)</li>
            <li>第一次用先点任务上的"<strong>试发</strong>",内容会发到微信"文件传输助手"给你自己核对,不打扰客户</li>
            <li>到点没赶上(软件没开/微信掉线)会标"已错过·不补发",不会半夜突然补一条;详见"各页面说明"第 6 节</li>
          </ul>

          <h4 class="help-h3">15. 企业微信怎么开始自动回复?</h4>
          <ul>
            <li>前提:套餐是<strong>专业版或畅享版</strong>(企业微信自动回复是这两档的功能;标准版卡片上会显示"升级解锁")</li>
            <li>在电脑上<strong>打开企业微信并登录</strong>,回到主页点「企业微信」卡片上的"开始接消息"(或点顶部"全部开始"两边一起开)</li>
            <li>名单、知识库、人设和个人微信<strong>完全共用</strong> —— 不用为企微单独设置一遍</li>
            <li>卡片显示"等窗口打开"= 企业微信没开着或收进了托盘;点开企业微信窗口即可自动接上(可以放到其他软件后面,但不要用右上角 × 收进托盘)</li>
          </ul>

          <h4 class="help-h3">16. 两边同时开着会互相抢吗?先回哪边?</h4>
          <p>不会乱。两条线<strong>同时监听</strong>消息,但发送是<strong>排队串行</strong>的 —— 哪边先来消息就先回哪边,一条回完再回下一条,不会同时操作导致内容错乱。处理记录里每条都标了"个微 / 企微"来源,方便核对。</p>

          <h4 class="help-h3">17. 企业微信窗口位置、大小变了要不要重新校准?</h4>
          <p>不用。软件按窗口实时位置动态计算点击区域,窗口大小您随意调整(建议不小于 800 × 600),不需要像老软件那样手动标定。</p>

          <h4 class="help-h3">18. 企业微信里群太多、红点刷屏,怎么让 AI 只接待新客户?</h4>
          <p>如果您加了很多活跃群、消息特别多,建议这样分工:<strong>AI 只接待新客户单聊,群聊留给您自己看</strong>。做法很简单:</p>
          <ul>
            <li>在企业微信里,对<strong>不想让 AI 处理的群</strong>:右键群名 → 打开"消息免打扰"</li>
            <li>设置后,群里的未读消息只显示一个小点,<strong>AI 不会再点开这些群</strong>,红点留给您自己看、自己回</li>
            <li>软件已自动识别免打扰群的小红点,不会把它误当成新消息去点开</li>
            <li>注意两条:<strong>客户单聊千万别设免打扰</strong>(设了 AI 也看不见、不会自动回);以后<strong>新建的群记得也设一下</strong></li>
          </ul>

          <hr class="help-hr" />

          <!-- 九、数据与隐私 (A23: 如实描述数据流) -->
          <h3 class="help-h2">九、数据与隐私</h3>
          <ul>
            <li><strong>本地存储</strong>:知识库、聊天记录、上传的素材都存在你电脑本地</li>
            <li><strong>消息文本的处理</strong>:自动回复触发时,该条消息文本会经运营方的 AI 代理服务发送给大模型,用于生成回复;完整说明见《隐私政策》(设置页可查看全文)</li>
            <li><strong>云端只管账号</strong>:注册、登录、有效期、支付信息存在云端(用于验证你买了套餐)</li>
            <li><strong>不干扰任何程序</strong>:不修改微信客户端,也不通过任何非官方通道操作它</li>
            <li><strong>不占用您的鼠标键盘</strong>:软件通过系统标准的界面消息通道操作微信窗口,您仍可正常使用电脑</li>
            <li><strong>你的控制权</strong>:点"先歇会儿"立即停止一切读取和操作;知识库和聊天记录随时可自行删除</li>
          </ul>

          <hr class="help-hr" />

          <!-- 十、协议与关于 -->
          <h3 class="help-h2">十、用户协议与关于</h3>
          <ul>
            <li><strong>《用户协议》《隐私政策》</strong>:在"设置"页可随时查看全文;注册时需勾选同意</li>
            <li><strong>问题反馈</strong>:设置页"收集日志"+"写邮件反馈",技术支持邮箱 22109906@qq.com</li>
          </ul>
          <hr class="help-hr" />
          <h3 class="help-h2">十一、公众号自动回复（v5.9.49 新增）</h3>
          <p>把你的<strong>微信公众号</strong>接进微客AI:粉丝在公众号留言,AI 约 5 秒内自动回答——<strong>电脑关机也在值守</strong>,公众号成为你的第二个获客入口。与个人微信共用同一份额度,不加价。</p>
          <ul>
            <li><strong>开通四步</strong>:「设置 → 公众号」页内有图文教程。①公众号后台「设置与开发→公众号设置」找到 <code>gh_</code> 开头的原始ID;②软件里填名称/原始ID(Token 已自动生成,不用管)完成绑定,拿到专属回调地址;③到微信开发者平台(developers.weixin.qq.com/platform)「开发接口管理→消息推送」粘贴地址与 Token,选<strong>明文模式+XML</strong> 点启用;④回软件勾选知识库条目点「把勾选发布到公众号」,约 5 分钟生效</li>
            <li><strong>个人订阅号也能用</strong>:无需微信认证、无需额外费用</li>
            <li><strong>知识库怎么管</strong>:公众号只回答你<strong>在「设置→公众号」里勾选发布</strong>的条目(来自「资料-知识库」);聊天里学到的内容不会自动上云。改答案=重新勾选发布一次</li>
            <li><strong>微信官方规则(启用前必读)</strong>:开启消息推送后,公众号后台自带的「自动回复」和「自定义菜单」将失效,接待全部交给本软件;停用即恢复原状。菜单里做过商城/官网导航的,先咨询客服再启用</li>
            <li><strong>转人工</strong>:话术配置里可填你的客服微信二维码图片地址,粉丝回复「人工」自动弹出;到期或额度用完,公众号自动切换提示话术,不会石沉大海</li>
            <li><strong>网页管理入口</strong>:不开电脑也能改公众号知识库——官网 dingdang.asia/microai/gzh/ 登录后管理</li>
          </ul>
          <hr class="help-hr" />
          <h3 class="help-h2">十二、联系官方客服</h3>
          <p>接入、配置、续费遇到任何问题，用<strong>微信</strong>扫码添加官方<strong>企业微信客服</strong>（人工一对一协助）；也可以发邮件至 22109906@qq.com。</p>
          <div style="text-align: center; margin: 12px 0;">
            <img src={wecomQr} alt="企业微信客服二维码" width="168" height="168" style="border-radius: 10px; background: #fff; padding: 8px;" />
            <p class="hint" style="margin-top: 6px;">微信扫一扫，添加企业微信客服</p>
          </div>
          <p>微客AI助手 {appVersion ? `v${appVersion}` : "（版本读取中）"} · 运营方: 上海由杉信息技术中心</p>
          <p class="help-foot">如有问题,联系软件卖家或客服,或发邮件至 22109906@qq.com。</p>
        </div>
      </div>
    </div>
  {/if}

  <!-- A23: 用户协议/隐私政策文档弹窗 -->
  {#if legalDlg}
    <div class="close-overlay" onclick={() => legalDlg = null}>
      <div class="close-dialog" onclick={(e) => e.stopPropagation()} style="width: min(860px, 94vw);">
        <div class="close-title">{legalDlg === "user" ? "用户协议" : "隐私政策"}</div>
        <div style="max-height: 65vh; overflow-y: auto; font-size: 13px; line-height: 1.9; white-space: pre-wrap; color: var(--text-2);">{legalDlg === "user" ? USER_AGREEMENT : PRIVACY_POLICY}</div>
        <div class="row" style="margin-top: 10px;">
          <button class="btn btn-primary btn-sm" onclick={() => legalDlg = null}>我知道了</button>
        </div>
      </div>
    </div>
  {/if}
  <!-- 9/28 审计P1: 全局轻提示 (notify) — 挂在页面级, 不受 page if 链与弹窗影响 -->
  {#if appToast}
    <div class="app-toast app-toast-{appToast.kind}" role="status">{appToast.msg}</div>
  {/if}
</main>

<style>
/* 批 A v4: 登录/注册/购买 (老板 8/25 拍板, 走云端账号) */
.auth-overlay {
  position: fixed; inset: 0; z-index: 9999;
  background: linear-gradient(135deg, var(--accent) 0%, var(--accent-active) 100%);
  display: flex; align-items: center; justify-content: center;
  padding: 20px;
}
/* A23: 注册页协议链接 */
.legal-link { color: var(--accent); cursor: pointer; text-decoration: underline; }
.auth-card {
  background: var(--bg-card, #fff);
  border-radius: 16px;
  padding: 28px 24px;            /* v5.6 紧凑: 32/28 → 28/24 (右内减 4px 修 forgot 贴边) */
  width: 100%; max-width: 380px;
  box-sizing: border-box;
  box-shadow: 0 20px 60px rgba(0, 0, 0, 0.3);
}
.auth-logo {
  display: flex; align-items: center; gap: 10px; justify-content: center;
  margin-bottom: 6px;
}
.auth-logo h1 {
  margin: 0; font-size: 22px; color: var(--text-primary, #111);
}
.auth-sub {
  text-align: center; font-size: 13px; color: var(--text-secondary, #666);
  margin: 0 0 24px;
}
.auth-title {
  font-size: 18px; margin: 0 0 16px; color: var(--text-primary, #111);
}
.auth-field {
  margin-bottom: 14px;
}
.auth-field label {
  display: block; font-size: 12px; color: var(--text-secondary, #666);
  margin-bottom: 4px;
}
.auth-field input {
  width: 100%; box-sizing: border-box;
  padding: 10px 12px; font-size: 14px;
  border: 1px solid var(--border-color, #e5e7eb);
  border-radius: 8px; background: var(--bg-input, #fff);
  color: var(--text-primary, #111);
  outline: none; transition: border-color 0.15s;
}
.auth-field input:focus { border-color: var(--accent); }
.auth-field.sms .sms-row {
  display: flex; gap: 8px;
}
.auth-field.sms input { flex: 1; }
.sms-btn {
  padding: 0 14px; font-size: 13px;
  background: var(--bg-button-secondary, #f3f4f6);
  color: var(--text-primary, #111);
  border: 1px solid var(--border-color, #e5e7eb);
  border-radius: 8px; cursor: pointer;
  white-space: nowrap;
}
.sms-btn:disabled { color: var(--text-tertiary, var(--text-3)); cursor: not-allowed; }
.auth-err {
  font-size: 13px; color: var(--danger); margin: 8px 0;
}
.auth-note {
  font-size: 13px; color: var(--success); margin: 8px 0;
}
.auth-note.subtle {
  color: var(--text-3);
  font-size: 12px;
}
/* 老板 8/26 17:19 拍板: 对勾必须左对齐到上面的输入框左边缘 */
.auth-remember {
  display: inline-flex;  /* 关键: 不撑满容器, 内容宽, 整组自然左对齐到 input 左边缘 */
  align-items: center; gap: 6px;
  font-size: 13px; color: var(--text-2);
  margin: 8px 0; cursor: pointer; user-select: none;
}
.auth-remember input[type="checkbox"] {
  width: 16px; height: 16px; cursor: pointer;
  accent-color: var(--brand-500, var(--accent));
  order: 2;  /* 老板要求"记住账号和密码"在对勾左边: 文字在 checkbox 左边 */
}
.auth-remember span {
  order: 1;
}
.auth-btn {
  width: 100%; padding: 12px; font-size: 15px; font-weight: 500;
  border: none; border-radius: 8px; cursor: pointer;
  background: var(--bg-button-secondary, #f3f4f6);
  color: var(--text-primary, #111);
  transition: opacity 0.15s;
}
.auth-btn:hover:not(:disabled) { opacity: 0.85; }
.auth-btn:disabled { opacity: 0.5; cursor: not-allowed; }
.auth-btn.primary {
  background: var(--accent); color: #fff;
  margin-top: 8px;
}
.auth-switch {
  text-align: center; font-size: 13px; color: var(--text-secondary, #666);
  margin-top: 14px;
}
.auth-switch a {
  color: var(--accent); cursor: pointer; text-decoration: none;
}
.auth-forgot {
  text-align: right; margin: 12px 0 0; font-size: 12px;     /* v5.9: 12px 上推开登录按钮, 不再被遮挡 */
  padding-right: 2px;
}
.auth-forgot a {
  color: var(--accent); cursor: pointer; text-decoration: none;
  display: inline-block;
}
.auth-forgot a:hover { text-decoration: underline; }
.auth-footer {
  text-align: center; font-size: 11px; color: var(--text-tertiary, var(--text-3));
  margin-top: 24px; padding-top: 16px; border-top: 1px solid var(--border-color, #e5e7eb);
}

/* 套餐徽章 (顶栏) */
.account-badge {
  display: flex; align-items: center; gap: 6px;
  padding: 4px 10px; font-size: 12px;
  border-radius: 999px;
  background: var(--bg-card, #fff);
  border: 1px solid var(--border-color, #e5e7eb);
}

/* 老板 8/26 12:59 拍板: 未激活横幅 (所有回复均为兜底, 非 AI) */
.license-banner {
  display: flex; align-items: center; gap: 10px;
  margin: 8px 16px 0;
  padding: 10px 14px;
  background: var(--warn-dim, #fffbeb);
  border: 1px solid color-mix(in srgb, var(--warn) 35%, transparent);
  border-radius: 10px;
  font-size: 13px;
  color: var(--warn);
}
.license-banner-icon {
  flex-shrink: 0;
  width: 20px; height: 20px;
  display: flex; align-items: center; justify-content: center;
  background: var(--warn); color: #fff;
  border-radius: 50%;
  font-weight: 700; font-size: 13px;
}
.license-banner-text { flex: 1; line-height: 1.5; }
.license-banner-text strong { color: var(--warn); }
.license-banner-btn {
  flex-shrink: 0;
  padding: 6px 16px;
  background: var(--warn); color: #fff;
  border: none; border-radius: 8px;
  font-size: 13px; font-weight: 600;
  cursor: pointer;
  transition: background 0.15s;
}
.license-banner-btn:hover { background: var(--warn); }

.account-badge.active { border-color: var(--success); color: var(--success); }
.account-badge .badge-icon { font-size: 10px; }
.account-badge .badge-action {
  padding: 2px 8px; font-size: 11px;
  background: var(--accent); color: #fff; border: none;
  border-radius: 6px; cursor: pointer;
}
.account-badge .badge-logout {
  width: 22px; height: 22px; padding: 0; font-size: 16px;
  background: transparent; color: var(--text-secondary, #666);
  border: none; cursor: pointer; line-height: 1;
}
.account-badge .badge-logout:hover { color: var(--danger); }
/* 老板 8/27 17:14+ 拍板: 徽章改为简洁"账号"按钮 */
.account-badge {
  display: flex; align-items: center; gap: 6px;
}
.badge-account-btn {
  padding: 4px 14px; font-size: 13px; font-weight: 600;
  background: var(--accent-dim); color: var(--accent);
  border: 1px solid var(--accent-dim);
  border-radius: 999px; cursor: pointer; line-height: 1.4;
  transition: all 0.15s;
  display: inline-flex; align-items: center; gap: 6px;
}
.badge-account-btn:hover {
  background: var(--accent); color: #fff;
}
/* 老板 8/28 16:25+ 拍板: 账号按钮根据激活状态显示颜色 + 状态文字 */
.badge-account-btn.badge-active {
  background: var(--success-dim);
  color: var(--success);
  border-color: var(--success-dim);
}
.badge-account-btn.badge-active:hover {
  background: var(--success); color: #fff;
}
.badge-account-btn.badge-inactive {
  background: var(--warn-dim);
  color: var(--warn);
  border-color: var(--warn-dim);
}
.badge-account-btn.badge-inactive:hover {
  background: var(--warn); color: #fff;
}
.badge-status-dot {
  width: 8px; height: 8px; border-radius: 50%;
  background: currentColor;
  display: inline-block;
}
.badge-status-text {
  font-size: 12px; font-weight: 500;
  opacity: 0.85;
}

/* 老板 8/27 17:14+ 拍板: 账号页 */
.account-detail {
  background: var(--bg-card, #fff);
  border: 1px solid var(--border-color, #e5e7eb);
  border-radius: 12px;
  overflow: hidden;
  margin-bottom: 16px;
}
.account-row {
  display: flex; align-items: center; justify-content: space-between;
  padding: 12px 16px;
  border-bottom: 1px solid var(--border-color, #f3f4f6);
  font-size: 14px;
}
.account-row:last-child { border-bottom: none; }
.account-label {
  color: var(--text-secondary, #666);
  font-size: 13px;
}
.account-row span:last-child {
  color: var(--text-primary, #1f2937);
  font-weight: 500;
}
.account-row .mono {
  font-family: 'Cascadia Code', Consolas, monospace;
  font-size: 13px;
  background: var(--accent-dim);
  padding: 2px 8px;
  border-radius: 4px;
}
.ok-text { color: var(--success) !important; font-weight: 600 !important; }

/* 老板 8/28 16:25+ 拍板: 账号页状态说明卡 (已激活绿色 / 未激活橙色) */
.account-status-card {
  background: var(--bg-card, #fff);
  border: 1px solid var(--border-color, #e5e7eb);
  border-radius: 12px;
  padding: 16px 18px;
  margin-top: 16px;
}
.account-status-card.account-status-inactive {
  background: var(--warn-dim);
  border-color: rgba(245, 158, 11, 0.35);
}
.account-status-card.account-status-active {
  background: var(--success-dim);
  border-color: rgba(16, 185, 129, 0.35);
}
.account-status-title {
  font-size: 15px; font-weight: 600;
  margin-bottom: 10px;
}
.account-status-inactive .account-status-title { color: var(--warn); }
.account-status-active .account-status-title { color: var(--success); }
.account-status-desc {
  font-size: 13px; line-height: 1.7;
  color: var(--text-primary, #374151);
  margin: 6px 0;
}
.account-status-desc strong { color: var(--text-primary, #111827); font-weight: 600; }
.account-status-btn { margin-top: 12px; }

/* 资料页添加卡片 (老板 8/27 17:14+ 拍板) */
.kb-add-card {
  background: var(--bg-card, #fff);
  border: 1px solid var(--border-color, #e5e7eb);
  border-radius: 12px;
  padding: 14px 16px;
  margin-bottom: 16px;
}
.kb-add-card textarea {
  width: 100%;
  resize: vertical;
  padding: 8px 10px;
  font-family: inherit;
  font-size: 13px;
  border: 1px solid var(--border-color, #e5e7eb);
  border-radius: 8px;
  box-sizing: border-box;
}


/* 套餐购买 */
.plans-grid {
  display: grid; grid-template-columns: repeat(3, 1fr);
  gap: 12px; margin: 16px 0;
}
.plan-card {
  padding: 16px 12px; text-align: center;
  border: 2px solid var(--border-color, #e5e7eb);
  border-radius: 12px; cursor: pointer;
  transition: all 0.15s;
  background: var(--bg-card, #fff);
}
.plan-card:hover { border-color: var(--accent); transform: translateY(-2px); }
.plan-card.selected {
  border-color: var(--accent);
  background: var(--accent-dim);
}
.plan-name { font-size: 14px; color: var(--text-secondary, #666); }
.plan-price { font-size: 24px; font-weight: 600; color: var(--accent); margin: 6px 0; }
.plan-days { font-size: 12px; color: var(--text-tertiary, var(--text-3)); }
.plan-label { font-size: 11px; color: var(--text-secondary, #666); margin-top: 4px; }

/* v5.6.0 (9/6 老板反馈"眼花缭乱"): 4档×3周期套餐表, 点格选中 */
.plan-table {
  width: 100%;
  border-collapse: separate;
  border-spacing: 0;
  margin: 14px 0;
  border: 2px solid var(--border-color, #e5e7eb);
  border-radius: 12px;
  overflow: hidden;
  font-size: 13px;
}
.plan-table th {
  background: var(--bg-secondary, #f9fafb);
  color: var(--text-secondary, #666);
  font-weight: 600;
  font-size: 12px;
  padding: 10px 8px;
  text-align: center;
  border-bottom: 1px solid var(--border-color, #e5e7eb);
}
.plan-table td {
  padding: 12px 8px;
  text-align: center;
  border-top: 1px solid var(--border-color, #e5e7eb);
}
.plan-table tbody tr:first-child td { border-top: none; }
.plan-table .pt-name {
  text-align: left;
  padding-left: 14px;
  font-weight: 600;
  color: var(--text-1, #111827);
  white-space: nowrap;
}
.plan-table .pt-name small {
  display: block;
  font-weight: 400;
  font-size: 11px;
  color: var(--text-tertiary, var(--text-3));
  margin-top: 2px;
}
.plan-table .pt-star {
  display: inline-block;
  background: linear-gradient(90deg, #f5a623, #ff7675);
  color: #fff;
  font-size: 10px;
  font-weight: 700;
  padding: 1px 7px;
  border-radius: 99px;
  margin-left: 6px;
  vertical-align: 1px;
}
.plan-table .pt-cell { cursor: pointer; transition: background 0.12s; }
.plan-table .pt-cell:hover { background: var(--accent-dim); }
.plan-table .pt-cell b { font-size: 16px; color: var(--accent); }
.plan-table .pt-cell small {
  display: block;
  font-size: 11px;
  color: var(--text-tertiary, var(--text-3));
  margin-top: 2px;
}
.plan-table .pt-cell.selected {
  background: var(--accent-dim);
  box-shadow: inset 0 0 0 2px var(--accent);
}
.plan-table .pt-dash { opacity: 0.35; }
.plan-table tr.hot td { background: rgba(245, 166, 35, 0.07); }
.plan-table tr.hot td.pt-cell.selected { background: var(--accent-dim); }

/* v5.6.0 (9/6 老板拍板): 人设身份 4 字段编辑器 (姓名/性别/生日/籍贯) */
.identity-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}
.identity-field { display: flex; flex-direction: column; gap: 4px; }
.identity-field label {
  font-size: 12px;
  color: var(--text-secondary, #666);
  font-weight: 500;
}
.identity-field input, .identity-field select {
  padding: 8px 10px;
  font-family: inherit;
  font-size: 13px;
  border: 1px solid var(--border-color, #e5e7eb);
  border-radius: 8px;
  background: var(--bg-card, #fff);
  color: var(--text-1, #111827);
  box-sizing: border-box;
  width: 100%;
}
.buy-btn { margin-top: 16px; }
.plans-tip {
  text-align: center; font-size: 12px; color: var(--text-tertiary, var(--text-3));
  margin-top: 12px;
}
.empty { padding: 32px; text-align: center; color: var(--text-secondary, #666); }
.highlight { color: var(--accent); }

/* 二维码支付弹窗 */
.qr-overlay {
  position: fixed; inset: 0; z-index: 9998;
  background: rgba(0, 0, 0, 0.5);
  display: flex; align-items: center; justify-content: center;
  padding: 20px;
}
.qr-card {
  background: var(--bg-card, #fff); border-radius: 16px;
  padding: 28px; max-width: 360px; width: 100%;
  text-align: center;
}
.qr-card h2 { margin: 0 0 8px; font-size: 18px; color: var(--text-primary, #111); }
.qr-plan, .qr-price { font-size: 14px; color: var(--text-secondary, #666); margin: 4px 0; }
/* M3 升级报价 */
.quote-line { display: flex; flex-wrap: wrap; gap: 8px; align-items: baseline; margin: 10px 0 6px; padding: 8px 12px; border: 1px solid var(--border, rgba(128,128,128,.25)); border-radius: 10px; font-size: 13px; color: var(--text-secondary, #666); background: rgba(128,128,128,.06); }
.quote-line b { color: var(--text-primary, inherit); }
.quote-line.quote-reject { border-color: var(--warn); color: var(--warn); background: var(--warn-dim, rgba(255,170,0,.08)); }
.qr-list-strike { opacity: .55; margin: 0 2px; }
.qr-img {
  width: 220px; height: 220px; margin: 16px auto;
  display: block; border: 1px solid var(--border-color, #e5e7eb);
}
.qr-expired {
  display: flex; flex-direction: column; align-items: center; justify-content: center;
  gap: 12px; color: var(--text-2); background: var(--bg-input); border-radius: var(--radius-sm);
}
.qr-expired p { margin: 0; font-size: 14px; }
.qr-tip { font-size: 13px; color: var(--text-secondary, #666); margin: 8px 0; }
.qr-tip.subtle { font-size: 11px; color: var(--text-tertiary, var(--text-3)); }
  :global(body) {
    font-family: var(--font);
    margin: 0;
    background: var(--bg);
    color: var(--text);
    font-size: 14px;
    -webkit-user-select: none;
    user-select: none;
  }
  main { max-width: 760px; margin: 0 auto; height: 100vh; display: flex; flex-direction: column; }
  section { flex: 1; padding: 16px 20px; overflow-y: auto; }

  /* 顶栏 */
  .topbar {
    display: flex; justify-content: space-between; align-items: center;
    padding: 0 14px; background: var(--card); border-bottom: 1px solid var(--border);
    height: var(--topbar-h, 40px);              /* v5.6 紧凑: 56→40 */
    flex-shrink: 0;
  }
  .brand { display: flex; align-items: center; gap: 8px; }
  /* v5.15 (老板 8/31 17:33+ 拍板): 顶栏"运行总览"按钮 (替代原 brand-name "微客AI助手" 字样) */
  .brand-home {
    display: inline-flex; align-items: center; gap: 6px;
    height: 30px; padding: 0 14px; border-radius: 8px;
    background: var(--accent-dim, color-mix(in srgb, var(--accent) 12%, transparent));
    border: 1px solid color-mix(in srgb, var(--accent) 34%, transparent);
    color: var(--accent); font-size: 14.5px; font-weight: 700;
    cursor: pointer; font-family: var(--font);
    box-shadow: 0 1px 5px color-mix(in srgb, var(--accent) 22%, transparent);
    transition: background var(--motion-fast), color var(--motion-fast), border-color var(--motion-fast), box-shadow var(--motion-fast), filter var(--motion-fast);
  }
  .brand-home:hover { filter: brightness(1.08); border-color: var(--accent); box-shadow: 0 2px 9px color-mix(in srgb, var(--accent) 30%, transparent); }
  .brand-home.active {
    background: var(--accent);
    color: #fff;
    border-color: var(--accent);
    box-shadow: 0 2px 10px color-mix(in srgb, var(--accent) 40%, transparent);
  }
  /* v5.7: 顶栏左侧侧栏折叠按钮 (双箭头 ↞↞ / 汉堡 ☰) */
  .top-fold {
    display: inline-flex; align-items: center; justify-content: center;
    width: 26px; height: 26px; padding: 0;
    border-radius: 6px; color: var(--text-2);
    background: transparent; border: 1px solid transparent; cursor: pointer;
    transition: all var(--motion-fast);
  }
  .top-fold:hover { color: var(--fg); background: var(--surface-2); border-color: var(--border); }
  .topbar > .top-fold { margin-right: 8px; }
  .top-status { display: flex; align-items: center; gap: 6px; font-size: 12px; color: var(--text-2); flex: 1; min-width: 0; justify-content: flex-end; }  /* v5.6: 13→12; 12-02 三合一: 吸收弹性空间, 右对齐 */
  /* v5.6: 顶置按钮 (运行时不让微信遮窗口) */
  .top-pin {
    display: inline-flex; align-items: center; gap: 4px;
    padding: 3px 8px; border-radius: 6px;
    font-size: 11px; line-height: 1; color: var(--text-3);
    background: transparent; border: 1px solid var(--border);
    cursor: pointer; margin-left: 6px; font-family: var(--font);
    transition: all var(--motion-fast);
  }
  .top-pin:hover { color: var(--fg); border-color: var(--border-strong); background: var(--surface-2); }
  .top-pin.on { color: var(--accent); border-color: var(--accent); background: var(--accent-dim); }

  /* 状态点 */
  .dot { width: 8px; height: 8px; border-radius: 50%; display: inline-block; }
  .dot.ok { background: var(--status-ok); }
  .dot.off { background: var(--status-idle); }
  .dot.kind-working { background: var(--brand); animation: pulse 1s infinite; }
  .dot.kind-success { background: var(--status-ok); }
  .dot.kind-warn { background: var(--status-warn); }
  .dot.kind-error { background: var(--status-err); }
  .dot.kind-idle { background: var(--status-idle); }
  @keyframes pulse { 50% { opacity: .4; } }

  /* 状态横幅 —— 12-02 (老板令「这3行合并为1行」): 首页横幅行并入顶栏, 只留状态点样式;
     .status-dot.kind-* 供顶栏使用, 颜色语义与 bannerKind 对齐 */
  .status-dot { width: 10px; height: 10px; border-radius: 50%; flex-shrink: 0; }
  .status-dot.kind-working { background: var(--brand); animation: pulse 1s infinite; }
  .status-dot.kind-success { background: var(--status-ok); }
  .status-dot.kind-warn { background: var(--status-warn); }
  .status-dot.kind-error { background: var(--status-err); }
  .status-dot.kind-idle { background: var(--status-idle); }
  .top-status-text { font-size: 12.5px; font-weight: 600; letter-spacing: .2px; color: var(--text-2); max-width: 240px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 0 1 auto; }
  /* 侧栏折叠 (窗口 520px): 顶栏放不下长文案/开关标签/额度胶囊文字, 自动隐藏, 只剩 点 + 启停键 + 顶置 + 账号点 */
  .topbar.collapsed .top-status-text, .topbar.collapsed .master-label, .topbar.collapsed .badge-status-text { display: none; }

  /* 主操作 */
  /* 12-02 总开关 (老板令): 并入顶栏的紧凑胶囊 (原通栏版随三合一并入此排) */
  .master-toggle {
    display: inline-flex; align-items: center; gap: 6px;
    height: 26px; padding: 0 4px 0 10px; border: none; border-radius: 999px;
    background: var(--bg-button-secondary); cursor: pointer;
    font-family: var(--font); font-size: 12px; font-weight: 600; color: var(--text-2);
    box-shadow: var(--neu-out-sm);
    transition: box-shadow var(--motion-fast) var(--ease-out), background var(--motion-fast);
  }
  .master-toggle:hover:not(:disabled) { filter: brightness(1.06); }
  .master-toggle:active:not(:disabled) { box-shadow: var(--neu-in); }
  .master-toggle:disabled { opacity: .5; cursor: not-allowed; }
  .master-toggle.on { color: var(--success); background: rgba(16, 185, 129, 0.1); }
  .master-label { white-space: nowrap; }
  .master-action { font-size: 11.5px; font-weight: 700; color: var(--text); background: var(--card); padding: 3px 10px; border-radius: 999px; white-space: nowrap; }
  .master-toggle.on .master-action { color: var(--danger); background: rgba(255, 69, 58, 0.12); }
  /* MERGE-20261130 阶段3 → 12-03 顶栏合并令: 双端监控压成一张两行卡 (原 .actions 双大卡 +
     line-card 内两行结构废止)。每行: 名称 + 状态徽章 + (撑开) + 启停 + 立即回复。 */
  .lines-card { display: flex; flex-direction: column; border: none; border-radius: var(--radius-lg); background: var(--card); box-shadow: var(--neu-out); margin-bottom: 10px; flex-shrink: 0; overflow: hidden; }
  .line-row { display: flex; align-items: center; gap: 8px; padding: 9px 14px; }
  .line-row + .line-row { border-top: 1px solid var(--border, #eef0f2); }
  .line-row-on { background: rgba(16, 185, 129, 0.045); }
  /* 12-01 定价终令 C21: 标准版企微行灰显 (专业版/畅享版解锁) */
  .line-row-locked { opacity: .55; }
  .line-name { font-weight: 600; color: var(--fg); white-space: nowrap; }
  .line-row-locked .line-name { color: var(--fg-mute, #9ca3af); }
  /* 12-07 老板令「不需要用哪个可以折叠隐藏」: 折叠窄条 / 隐藏恢复细条 / 行内小按钮 */
  .line-row-fold { padding: 5px 14px; }
  .line-ui-btn { height: 26px; padding: 0 8px; font-size: 12px; }
  .lines-restore { display: flex; align-items: center; gap: 8px; padding: 3px 14px 4px; border-top: 1px solid var(--border, #eef0f2); font-size: 12px; color: var(--fg-mute, #9ca3af); }
  .lines-restore .line-ui-btn { margin-left: auto; }
  .line-card-badge { display: inline-flex; align-items: center; gap: 4px; font-size: 11px; color: var(--text-3); background: var(--bg-button-secondary); padding: 2px 8px; border-radius: 10px; white-space: nowrap; }
  .line-card-badge.ok { color: var(--success); background: rgba(16, 185, 129, 0.1); }
  .line-card-badge.pend { color: var(--warn); background: rgba(245, 166, 35, 0.1); }
  .line-card-dot { width: 6px; height: 6px; border-radius: 50%; background: currentColor; }
  .line-row-spacer { flex: 1; }
  /* v5.4.4 (老板 8/29 13:56+ 拍板): 首页重排版 — 锁定一屏高, 事件流弹性伸缩,
     画像卡固定上限内部滚动, 状态条钉底; 修复画像卡被挤出只剩标题条 */
  .home { display: flex; flex-direction: column; flex: 1; min-height: 0; height: 100%; }

  /* ==== v5.8.24 统一按钮体系 · 立体软 UI (老板 9/16: 按钮像真的按钮) ====
     全 app 唯一按钮真身: 默认凸起 (--neu-out 双向光影), 按下凹进 (--neu-in 内阴影);
     主/危险键用品牌色渐变 + 同色投影。高度/字号/圆角全部钉死。 */
  .btn {
    display: inline-flex; align-items: center; gap: 6px; justify-content: center;
    height: 34px; padding: 0 16px; border-radius: var(--radius); border: none;
    font-size: 13px; font-weight: 600; letter-spacing: .2px; cursor: pointer; font-family: var(--font);
    background: linear-gradient(180deg, var(--surface-2), var(--bg-button-secondary));
    color: var(--text);
    box-shadow: var(--neu-out-sm);
    transition: box-shadow var(--motion-fast) var(--ease-out), transform var(--motion-fast) var(--ease-out), background var(--motion-fast);
  }
  .btn:active { transform: scale(.98); box-shadow: var(--neu-in); background: var(--bg-button-secondary); }
  .btn:disabled { opacity: .45; cursor: not-allowed; }
  /* 悬停微抬 (只作用于中性键; 主/危险键走 filter 提亮, 避免盖掉品牌投影) */
  .btn:hover:not(:disabled):not(.btn-primary):not(.btn-danger):not(.btn-cta-primary):not(.btn-cta-danger) { box-shadow: var(--neu-out); }
  .btn-primary {
    background: linear-gradient(180deg, var(--accent-hover), var(--accent));
    color: var(--accent-on);
    box-shadow: 0 5px 14px var(--accent-glow);
  }
  .btn-primary:hover:not(:disabled) { background: linear-gradient(180deg, var(--accent), var(--accent-active)); }
  .btn-primary:active:not(:disabled) { box-shadow: var(--neu-in); background: var(--accent-active); }
  .btn-secondary {
    background: linear-gradient(180deg, var(--surface-2), var(--bg-button-secondary));
    color: var(--text);
  }
  .btn-secondary:hover:not(:disabled) { background: var(--surface-3); }
  .btn-danger {
    background: linear-gradient(180deg, color-mix(in srgb, var(--danger) 88%, white), var(--danger));
    color: #fff;
    box-shadow: 0 5px 14px var(--danger-dim);
  }
  .btn-danger:hover:not(:disabled) { background: linear-gradient(180deg, var(--danger), var(--wx-red-hover)); }
  .btn-danger:active:not(:disabled) { box-shadow: var(--neu-in); background: var(--wx-red-hover); }
  .btn-ghost { background: transparent; color: var(--text-2); border: 1px solid var(--border); box-shadow: none; }
  .btn-ghost:hover:not(:disabled) { background: var(--hover-bg); color: var(--text); }
  .btn-sm { height: 28px; padding: 0 12px; font-size: 12px; border-radius: var(--radius-sm); box-shadow: var(--neu-out-sm); }

  /* 首页主操作: 同高/同字号/同圆角的立体键 (12-02 UI 收紧: 48px 大键 → 34px, 主开关:立即回复 = 1.3:1) */
  .btn-cta-primary, .btn-cta-danger, .actions .btn-secondary {
    flex: 1.3; min-height: 34px; height: 34px; font-size: 13px; font-weight: 600;
    border-radius: 10px; border: none; cursor: pointer;
    display: inline-flex; align-items: center; justify-content: center; gap: 6px;
    transition: all var(--motion-fast) var(--ease-out);
  }
  .actions .btn-secondary { flex: 1; }
  .btn-cta-primary {
    background: linear-gradient(180deg, var(--accent-hover) 0%, var(--accent) 55%, var(--accent-active) 100%);
    color: var(--accent-on);
    box-shadow: 0 8px 20px var(--accent-glow), inset 0 1px 0 rgba(255,255,255,.35);
    text-shadow: 0 1px 1px rgba(0,0,0,.15);
  }
  .btn-cta-primary:hover:not(:disabled) { filter: brightness(1.06); }
  .btn-cta-danger {
    background: linear-gradient(180deg, color-mix(in srgb, var(--danger) 86%, white) 0%, var(--danger) 60%, var(--wx-red-hover) 100%);
    color: #fff;
    box-shadow: 0 8px 20px var(--danger-dim), inset 0 1px 0 rgba(255,255,255,.30);
    text-shadow: 0 1px 1px rgba(0,0,0,.15);
  }
  .btn-cta-danger:hover:not(:disabled) { filter: brightness(1.05); }
  .btn-cta-primary:active, .btn-cta-danger:active {
    transform: scale(.985);
    box-shadow: var(--neu-in);
  }
  .actions .btn-secondary:active { box-shadow: var(--neu-in); background: var(--bg-button-secondary); }

  /* v5.3 CURRENT FLOW 时间线 - 老板 8/26 16:46+ 拍板: 扩大窗口 (180→360)
     v5.18 (老板 18:35+ 拍板): 减小底部空白宽边 — 8/10px padding + 8px margin */
  .flow {
    background: var(--card); border-radius: var(--radius); padding: 8px 12px; margin-bottom: 8px;
    max-height: 360px; overflow-y: auto;
  }
  /* v5.3.3 老板 16:46+ 拍板 A: 实时事件流为主区, 弹性伸缩 (v5.4.4: min-height 280→140 给画像卡腾位)
     v5.18: margin-bottom 10→6 */
  .flow-main {
    flex: 1 1 auto; min-height: 140px; max-height: none; margin-bottom: 6px;
  }
  /* 11/29 消息处理记录卡片 (极简版: 过程结果 + AI 问答同一张卡) */
  .feed-card { padding: 8px 2px; border-bottom: 1px solid var(--border); }
  .feed-card:last-child { border-bottom: none; }
  .feed-card-slim { padding: 6px 2px; }
  .feed-card-slim .feed-q { margin-bottom: 1px; }
  /* 12-02 UI 收紧: 卡片操作键轻量化 (24px / 淡灰无边框文字键, 存库键淡蓝主色) */
  .feed-acts .btn { height: 24px; padding: 0 9px; font-size: 11.5px; border-radius: 8px; box-shadow: none; background: transparent; color: var(--text-3); }
  .feed-acts .btn:hover:not(:disabled) { background: var(--bg-button-secondary); color: var(--text-2); }
  .feed-acts .btn:active:not(:disabled) { box-shadow: var(--neu-in); }
  .feed-acts .btn-primary { background: rgba(10, 132, 255, 0.1); color: var(--accent); }
  .feed-acts .btn-primary:hover:not(:disabled) { background: rgba(10, 132, 255, 0.18); color: var(--accent); }
  .feed-meta { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; font-size: 11px; color: var(--text-hint); margin-bottom: 4px; }
  .feed-src { font-size: 10px; padding: 1px 6px; border-radius: 6px; background: var(--bg-button-secondary); color: var(--text-2); font-weight: 500; }
  .feed-src-wecom { background: rgba(59, 130, 246, 0.1); color: var(--accent); }
  .feed-chat { font-weight: 600; }
  .feed-tag { padding: 0 6px; border-radius: 8px; background: var(--bg-button-secondary); font-size: 10px; }
  .feed-tag-ok { color: var(--success); }
  .feed-tag-skip { color: var(--text-hint); }
  .feed-tag-bad { color: var(--danger); }
  .feed-tag-edited { color: var(--danger); }
  .feed-conf { margin-left: auto; }
  /* 11/29 (老板令): 当天统计 + 只看待确认 / AI 总结 */
  .feed-bar { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; font-size: 11px; color: var(--text-hint); margin-bottom: 6px; }
  .feed-bar-actions { display: flex; gap: 6px; margin-left: auto; }
  .feed-summary { border: 1px solid var(--border); border-radius: 8px; padding: 8px 10px; margin-bottom: 8px; background: var(--bg-button-secondary); }
  .feed-summary-h { display: flex; align-items: center; gap: 6px; font-size: 12px; font-weight: 600; margin-bottom: 6px; }
  .feed-summary-body { font-size: 12px; line-height: 1.6; white-space: pre-wrap; word-break: break-all; }
  .feed-q { font-size: 12px; color: var(--text-2); margin-bottom: 3px; word-break: break-all; }
  .feed-a { font-size: 13px; line-height: 1.5; word-break: break-all; }
  .feed-reason { font-size: 12px; color: var(--text-hint); word-break: break-all; }
  /* v5.4.4 (老板 8/29 13:56+ 拍板): 画像卡固定上限内部滚动, 不再被挤出视口
     v5.18: margin-bottom 10→6 */
  .flow-profile {
    flex: 0 0 auto; min-height: 0; max-height: 180px; overflow-y: auto; margin-bottom: 6px;
  }

  /* v5.3.3 状态条 (对标 .NET WinForms 状态栏)
     v5.18: 减小底部宽边 — padding 8/12→6/10, margin-bottom 12→6 */
  .status-bar {
    display: flex; align-items: center; gap: 8px; flex-wrap: wrap;
    padding: 6px 10px; font-size: 12px; color: var(--text-2);
    background: var(--card); border-radius: var(--radius); margin-bottom: 6px;
    border-top: 1px solid var(--border-color, #e5e7eb);
    flex-shrink: 0;
  }
  .status-bar-item { display: inline-flex; align-items: center; gap: 5px; }
  .status-bar-sep { color: var(--text-3, var(--border-strong)); font-weight: 300; }
  .status-bar .dot { width: 6px; height: 6px; border-radius: 50%; display: inline-block; }
  .status-bar .dot.ok { background: var(--success); }
  .status-bar .dot.off { background: var(--danger); }

  /* v5.3.3 规则系统样式 */
  .rules-section { display: flex; flex-direction: column; gap: 12px; }
  /* v5.18 (老板 18:35+ 拍板): 联系人菜单项 section */
  .contacts-section { display: flex; flex-direction: column; gap: 10px; }
  .contacts-section .card-grid { grid-template-columns: 1fr; gap: 8px; }
  .contacts-section .card { padding: 10px 12px; }
  .contacts-section .card-title { font-size: 14px; }
  .contacts-section .card-desc { font-size: 12px; line-height: 1.5; }
  .contacts-section .card-meta { font-size: 11px; color: var(--text-hint); }
  .rule-card {
    background: var(--card); border-radius: var(--radius); padding: 14px 16px;
    border: 1px solid var(--border-color, #e5e7eb);
  }
  .rule-card-head {
    display: flex; align-items: center; gap: 10px; margin-bottom: 8px;
  }
  .rule-card-icon { color: var(--brand-500, var(--accent)); display: inline-flex; }
  .rule-card-title { font-size: 15px; font-weight: 600; flex: 1; }
  /* PRO 专属徽标 (老板 9/8: 快递查询/位置卡片挂标) */
  .pro-badge {
    font-size: 10px; font-weight: 700; letter-spacing: 0.5px;
    color: var(--text-2); border: 1px solid var(--border-strong);
    border-radius: 4px; padding: 1px 6px; margin-left: 6px; flex-shrink: 0;
  }
  .rule-card-desc { font-size: 13px; color: var(--text-2); margin: 4px 0 10px; }
  /* 开关 */
  .rule-switch { position: relative; display: inline-block; width: 36px; height: 20px; cursor: pointer; }
  .rule-switch input { opacity: 0; width: 0; height: 0; }
  .rule-switch-slider {
    position: absolute; inset: 0; background: var(--border-strong); border-radius: 999px;
    transition: 0.2s;
  }
  .rule-switch-slider::before {
    content: ""; position: absolute; width: 16px; height: 16px;
    left: 2px; top: 2px; background: #fff; border-radius: 50%; transition: 0.2s;
  }
  .rule-switch input:checked + .rule-switch-slider { background: var(--brand-500, var(--accent)); }
  .rule-switch input:checked + .rule-switch-slider::before { transform: translateX(16px); }
  /* 关键词列表 */
  .rule-list { display: flex; flex-direction: column; gap: 6px; margin-bottom: 10px; }
  .rule-list-item {
    display: flex; align-items: center; gap: 8px;
    padding: 8px 10px; background: var(--bg-page, #f8fafc);
    border-radius: var(--radius-sm, 6px); font-size: 13px;
  }
  .rule-list-key { font-weight: 600; color: var(--brand-500, var(--accent)); white-space: nowrap; }
  .rule-list-arrow { color: var(--text-3, #94a3b8); }
  .rule-list-val { flex: 1; color: var(--text-1); overflow: hidden; text-overflow: ellipsis; }
  .rule-del {
    width: 22px; height: 22px; border: none; background: transparent;
    color: var(--text-3); font-size: 18px; line-height: 1;
    border-radius: 50%; cursor: pointer; transition: 0.15s;
  }
  .rule-del:hover { background: var(--danger-dim); color: var(--danger); }
  /* 添加行 */
  .rule-add { display: flex; gap: 6px; align-items: center; }
  .rule-add .rule-input { flex: 1; }
  .rule-add-btn { white-space: nowrap; padding: 6px 14px; font-size: 13px; }
  /* 时段行 */
  .rule-time-row { display: flex; align-items: center; gap: 8px; font-size: 13px; color: var(--text-2); }
  .rule-time-label { color: var(--text-2); }
  .rule-input {
    padding: 6px 10px; border: 1px solid var(--border-color, #e5e7eb);
    border-radius: var(--radius-sm, 6px); font-size: 13px; outline: none;
    background: var(--bg-page, #f8fafc); color: var(--text-1);
  }
  .rule-input:focus { border-color: var(--brand-500, var(--accent)); }
  .rule-input-time { width: 110px; }
  /* v5.6.1 (老板 9/7 ①): 学习进度面板 */
  .learn-progress {
    border: 1px solid var(--border-soft, #e5e7eb);
    border-radius: 10px;
    padding: 10px 14px;
    margin: 10px 0;
    background: var(--surface-2, #f9fafb);
  }
  .learn-progress-text { font-size: 12.5px; font-weight: 600; margin-bottom: 8px; }
  .learn-bar { height: 6px; border-radius: 3px; background: var(--border-soft, #e5e7eb); overflow: hidden; margin-top: 5px; }
  .learn-bar i { display: block; height: 100%; background: var(--accent); transition: width .5s ease; }
  .learn-bar-active { background: transparent; height: 4px; }
  .learn-bar-active i { width: 30%; animation: learnslide 1.2s linear infinite; }
  @keyframes learnslide {
    0% { transform: translateX(-110%); }
    100% { transform: translateX(400%); }
  }
  /* A27: 回复节奏切换按钮 (rule-input 复用样式 + 选中态) */
  button.rule-input { cursor: pointer; }
  button.rule-input.active {
    border-color: var(--brand-500, var(--accent));
    background: var(--brand-50, var(--accent-dim, #eef2ff));
    color: var(--brand-600, var(--accent));
    font-weight: 600;
  }
  .rule-warn {
    font-size: 12px; color: var(--warn); background: var(--warn-dim);
    padding: 8px 10px; border-radius: var(--radius-sm, 6px);
  }
  /* ===== 定时发送页 (sched_*) ===== */
  .sched-task-list { display: flex; flex-direction: column; gap: 10px; margin-bottom: 14px; }
  .sched-task-head { display: flex; align-items: center; gap: 8px; margin-bottom: 8px; }
  .sched-task-name { font-size: 15px; font-weight: 600; flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sched-badge {
    font-size: 11px; padding: 2px 8px; border-radius: 999px; flex-shrink: 0;
    background: var(--bg-page, #f1f5f9); color: var(--text-3);
    border: 1px solid var(--border-color, #e5e7eb);
  }
  .sched-badge.on { color: var(--wx-green); border-color: var(--wx-green); background: transparent; }
  .sched-badge.missed {
    color: var(--danger); border-color: var(--danger);
    background: var(--danger-dim); font-weight: 600;
  }
  .sched-task-grid {
    display: grid; grid-template-columns: 64px 1fr; gap: 4px 8px;
    font-size: 13px; margin-bottom: 10px;
  }
  .sched-k { color: var(--text-3); }
  .sched-v { color: var(--text-1); word-break: break-all; min-width: 0; }
  .sched-task-ops { display: flex; gap: 6px; flex-wrap: wrap; }
  .sched-count { font-size: 12px; color: var(--text-3); }
  .sched-chips { display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 10px; }
  .sched-chip {
    display: inline-flex; align-items: center; gap: 4px; font-size: 12.5px;
    padding: 3px 10px; border-radius: 999px;
    background: var(--bg-page, #f1f5f9); border: 1px solid var(--border-color, #e5e7eb);
  }
  .sched-chip-del {
    border: none; background: transparent; color: var(--text-3); cursor: pointer;
    font-size: 14px; line-height: 1; padding: 0 2px;
  }
  .sched-chip-del:hover { color: var(--danger); }
  .sched-runs-wrap { overflow-x: auto; }
  .sched-runs { width: 100%; border-collapse: collapse; font-size: 12.5px; }
  .sched-runs th, .sched-runs td {
    text-align: left; padding: 6px 8px; vertical-align: top;
    border-bottom: 1px solid var(--border-color, #e5e7eb);
  }
  .sched-runs th { color: var(--text-3); font-weight: 500; white-space: nowrap; }
  .sched-runs-time { white-space: nowrap; color: var(--text-2); }
  .sched-runs-preview { max-width: 260px; word-break: break-all; }
  .sched-outcome { white-space: nowrap; }
  .sched-outcome.ok { color: var(--wx-green); }
  .sched-outcome.fail { color: var(--danger); }
  /* 新建/编辑任务弹层 */
  .sched-mask {
    position: fixed; inset: 0; background: rgba(15, 23, 42, 0.45);
    display: flex; align-items: center; justify-content: center;
    z-index: 60; padding: 16px;
  }
  .sched-modal {
    background: var(--card, #fff); border-radius: var(--radius, 10px);
    border: 1px solid var(--border-color, #e5e7eb);
    width: 560px; max-width: 100%; max-height: 86vh; overflow-y: auto;
    padding: 16px 18px;
  }
  .sched-modal-title { display: flex; align-items: center; font-size: 15px; font-weight: 600; margin-bottom: 10px; }
  .sched-modal-title .rule-del { margin-left: auto; }
  .sched-form-row { margin-bottom: 12px; }
  .sched-form-label { display: block; font-size: 12.5px; color: var(--text-2); margin-bottom: 5px; }
  .sched-form-input {
    width: 100%; box-sizing: border-box; padding: 7px 10px;
    border: 1px solid var(--border-color, #e5e7eb); border-radius: var(--radius-sm, 6px);
    font-size: 13px; outline: none;
    background: var(--bg-page, #f8fafc); color: var(--text-1);
  }
  .sched-form-input:focus { border-color: var(--brand-500, var(--accent)); }
  .sched-target-pick { display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 8px; }
  .sched-pick-chip {
    font-size: 12.5px; padding: 3px 10px; border-radius: 999px; cursor: pointer;
    border: 1px solid var(--border-color, #e5e7eb);
    background: var(--bg-page, #f8fafc); color: var(--text-2);
  }
  .sched-pick-chip.selected {
    border-color: var(--brand-500, var(--accent));
    background: var(--brand-50, var(--accent-dim, #eef2ff));
    color: var(--brand-600, var(--accent)); font-weight: 600;
  }
  .sched-text-item { display: flex; gap: 6px; align-items: flex-start; margin-bottom: 6px; }
  .sched-text-item textarea {
    flex: 1; min-height: 56px; resize: vertical; font-family: inherit;
    padding: 7px 10px; border: 1px solid var(--border-color, #e5e7eb);
    border-radius: var(--radius-sm, 6px); font-size: 13px; outline: none;
    background: var(--bg-page, #f8fafc); color: var(--text-1);
  }
  .sched-text-item textarea:focus { border-color: var(--brand-500, var(--accent)); }
  .sched-kind-row { display: flex; gap: 14px; flex-wrap: wrap; font-size: 13px; margin-bottom: 8px; }
  .sched-kind-row label { display: inline-flex; align-items: center; gap: 4px; cursor: pointer; }
  .sched-week-row { display: flex; gap: 6px; flex-wrap: wrap; }
  .sched-week-btn {
    font-size: 12.5px; padding: 3px 10px; border-radius: 6px; cursor: pointer;
    border: 1px solid var(--border-color, #e5e7eb);
    background: var(--bg-page, #f8fafc); color: var(--text-2);
  }
  .sched-week-btn.selected {
    border-color: var(--brand-500, var(--accent));
    background: var(--brand-50, var(--accent-dim, #eef2ff));
    color: var(--brand-600, var(--accent)); font-weight: 600;
  }
  .sched-err { font-size: 13px; color: var(--danger); margin: 6px 0; }
  .sched-modal-ops { display: flex; gap: 8px; justify-content: flex-end; margin-top: 12px; }
  /* v5.9.42c 第一性原理优化: 倒计时主位 / 轮换「下次」标 / 单次快捷钮 / 记录过滤 */
  .sched-cd { color: var(--brand-600, var(--accent)); font-weight: 600; }
  .sched-next-chip {
    flex-shrink: 0; font-size: 11px; font-weight: 600; color: #fff;
    background: var(--brand-500, var(--accent)); border-radius: 4px;
    padding: 1px 6px; margin-top: 6px;
  }
  .sched-at-row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .sched-run-filter {
    font-size: 12.5px; padding: 3px 8px; border-radius: 6px; margin-left: 4px;
    border: 1px solid var(--border-color, #e5e7eb);
    background: var(--bg-page, #f8fafc); color: var(--text-2);
  }
  /* F2: KB 时效提醒条 (黄点警示样式, 复用 --warn 变量) */
  .kb-stale-bar {
    display: flex; align-items: center; gap: 10px; flex-wrap: wrap;
    font-size: 12.5px; color: var(--warn); background: var(--warn-dim);
    border: 1px solid var(--warn);
    padding: 8px 12px; border-radius: var(--radius-sm, 6px); margin-bottom: 12px;
  }
  .kb-stale-dot { width: 8px; height: 8px; border-radius: 50%; background: var(--warn); flex-shrink: 0; }
  .kb-stale-text { flex: 1; min-width: 200px; }
  /* F4: KB 冲突裁决 (新 vs 旧 两栏对比) */
  .conflict-item {
    background: var(--card); border: 1px solid var(--border);
    border-radius: var(--radius-sm, 6px); padding: 10px 12px; margin-bottom: 8px;
  }
  .conflict-cols { display: flex; gap: 10px; margin-top: 8px; flex-wrap: wrap; }
  .conflict-col {
    flex: 1; min-width: 220px; background: var(--surface-2, var(--bg));
    border-radius: var(--radius-sm, 6px); padding: 8px 10px; font-size: 12px;
  }
  .conflict-col-tag { font-size: 11px; font-weight: 600; color: var(--text-3); margin-bottom: 4px; }
  .conflict-col .kb-a { padding-right: 0; }
  .conflict-sim { font-size: 11px; color: var(--text-3); }
  .flow-item {
    display: flex; align-items: center; gap: 8px; padding: 3px 0;
    font-size: 12px; color: var(--text-2);
    border-bottom: 1px solid var(--border);
  }
  .flow-item:last-child { border-bottom: none; }
  .flow-time { color: var(--text-3); font-size: 11px; flex-shrink: 0; font-family: ui-monospace, monospace; }
  .flow-dot { width: 6px; height: 6px; border-radius: 50%; flex-shrink: 0; background: var(--text-3); }
  .flow-dot.kind-working { background: var(--brand); animation: pulse 1s infinite; }
  .flow-dot.kind-success { background: var(--wx-green); }
  .flow-dot.kind-warn { background: var(--status-warn); }
  .flow-dot.kind-error { background: var(--wx-red); }
  .flow-dot.kind-idle { background: var(--status-idle); }
  /* 老板 8/28 07:12+ 拍板: 阶段标签 + 联系人高亮 */
  /* A42: 需人工红标 */
  .boss-flag { color: #ef4444; font-weight: 700; }
  .flow-stage {
    color: var(--text-3); font-size: 11px; flex-shrink: 0;
    background: var(--bg-elev); padding: 1px 6px; border-radius: 3px;
    min-width: 32px; text-align: center;
  }
  .flow-chat {
    color: var(--brand); font-size: 12px; flex-shrink: 0; font-weight: 600;
  }
  .flow-text { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  /* v5.3 统计驾驶舱 4 宫格 */
  /* 9/20 老板拍板(排障地基): 最近处理记录列表 */
  .trace-list {
    margin-top: 10px; background: var(--bg); border-radius: var(--radius-sm);
    padding: 6px 10px; max-height: 260px; overflow-y: auto;
  }
  .trace-line {
    display: flex; align-items: baseline; gap: 8px; font-size: 12px;
    color: var(--text-2); padding: 3px 0; border-bottom: 1px solid var(--border);
  }
  .trace-line:last-child { border-bottom: none; }
  .trace-time { color: var(--text-3); flex-shrink: 0; font-variant-numeric: tabular-nums; }
  .trace-badge { flex-shrink: 0; padding: 1px 6px; border-radius: 4px; font-size: 11px; }
  .trace-badge.trace-ok { background: var(--status-ok); color: #fff; }
  .trace-badge.trace-skipped { background: var(--status-warn); color: #fff; }
  .trace-badge.trace-failed { background: var(--status-err); color: #fff; }
  .trace-chat { flex-shrink: 0; font-weight: 600; color: var(--text); }
  .trace-reason { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  .skip-stats {
    background: var(--bg); border-radius: var(--radius-sm); padding: 6px 12px;
    font-size: 11px; color: var(--text-3); margin-bottom: 12px;
    font-family: ui-monospace, monospace;
  }

  /* v5.3 主题切换按钮 (顶栏) */
  .theme-toggle {
    background: transparent; border: 1px solid var(--border); border-radius: 50%;
    width: 28px; height: 28px; cursor: pointer; font-size: 14px;
    display: inline-flex; align-items: center; justify-content: center;
    color: var(--text-2); transition: all .15s;
  }
  .theme-toggle:hover { background: var(--bg); color: var(--text); }
  .theme-buttons { display: flex; gap: 4px; }
  .theme-btn {
    padding: 4px 12px; border-radius: var(--radius-sm); border: 1px solid var(--border);
    background: transparent; cursor: pointer; font-size: 12px; color: var(--text-2);
  }
  .theme-btn.active { background: var(--wx-green); color: #fff; border-color: var(--wx-green); }

  /* v5.3 kbd */
  kbd {
    display: inline-block; padding: 1px 6px; border: 1px solid var(--border);
    border-radius: 4px; font-family: ui-monospace, monospace; font-size: 11px;
    background: var(--bg); color: var(--text); margin: 0 2px;
  }

  /* 运行信息 */

  .section-title { font-size: 13px; font-weight: 600; color: var(--text-2); letter-spacing: .3px; margin-bottom: 8px; }
  .sub-title { font-size: 13px; color: var(--text-2); margin: 10px 0 6px; }
  .hint { font-size: 12px; color: var(--text-3); margin: 0 0 12px; }
  .empty { color: var(--text-3); font-size: 13px; padding: 20px 0; text-align: center; }
  .note { font-size: 13px; color: var(--wx-green); margin: 8px 0; }
  .recent-item { display: flex; gap: 10px; padding: 8px 0; border-bottom: 1px solid var(--border); font-size: 13px; }
  .recent-item:last-child { border-bottom: none; }

  /* 卡片 */
  .card {
    background: var(--card); border: 1px solid var(--border); border-radius: var(--radius);
    padding: 14px; cursor: pointer; transition: box-shadow .15s;
  }
  .card:hover { box-shadow: 0 2px 8px rgba(26,26,26,.08); }
  .card.active { border-color: var(--wx-green); }
  .card-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); gap: 10px; }
  .card-icon { color: var(--brand); margin-bottom: 6px; }
  .card-title { font-weight: 500; font-size: 14px; }
  .card-desc { font-size: 12px; color: var(--text-3); margin-top: 2px; }

  /* 资料条目 */
  .kb-item { background: var(--card); border-radius: var(--radius-sm); padding: 10px 12px; margin-bottom: 8px; position: relative; }
  .kb-item.locked { opacity: 0.78; border-left: 2px solid var(--text-3); }
  .kb-item.locked .kb-tag { background: var(--surface-2); padding: 2px 6px; border-radius: 4px; }
  .kb-item .btn { margin-left: 4px; }
  .kb-q { font-weight: 500; font-size: 13px; }
  .kb-a { font-size: 13px; color: var(--text-2); margin-top: 2px; padding-right: 80px; }
  .kb-tag { position: absolute; top: 8px; right: 10px; font-size: 11px; color: var(--text-3); }
  .kb-tag.locked { color: var(--text-3); }
  .kb-tag.business { color: var(--warn); }

  /* 2026-08-31: KB 分组 (内置方法论 / 内置兜底) */
  .kb-group {
    background: var(--bg-card);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 10px 12px;
    margin: 14px 0;
  }
  .kb-group-h {
    display: flex; align-items: center; gap: 8px;
    padding-bottom: 8px; border-bottom: 1px solid var(--border-soft);
    margin-bottom: 10px;
  }
  .kb-group-icon { font-size: 14px; }
  .kb-group-title { font-weight: 600; font-size: 13px; }
  .kb-group-hint { font-size: 11px; color: var(--text-3); flex: 1; }

  /* A41: 首页今日累计数字卡片 */
  .today-cards { display: flex; gap: 10px; margin: 0 0 10px; }
  /* v5.8.11 首启引导 + 空名单告警 */
  .onboard-warn {
    display: flex; align-items: center; gap: 10px; flex-wrap: wrap;
    background: rgba(245, 166, 35, .12);
    border: 1px solid rgba(245, 166, 35, .45);
    color: var(--fg, #1f2937);
    border-radius: var(--radius-sm, 8px);
    padding: 10px 12px; margin-bottom: 10px; font-size: 13px; line-height: 1.6;
  }
  .onboard-warn b { color: #b45309; }
  .onboard-link {
    background: none; border: none; color: var(--accent, #007AFF);
    font-weight: 600; cursor: pointer; padding: 0; font-size: 13px;
  }
  /* v5.8.24 立体化: 引导卡凸起, 三步做成可按的小凸块, 完成态凹进 */
  .onboard-card {
    background: var(--card); border: none;
    box-shadow: var(--neu-out);
    border-radius: var(--radius-lg); padding: 14px 16px; margin-bottom: 10px;
  }
  .onboard-head { display: flex; align-items: center; justify-content: space-between; font-weight: 700; font-size: 14px; margin-bottom: 10px; }
  .onboard-x { background: none; border: none; cursor: pointer; color: var(--text-3); font-size: 14px; padding: 0 2px; }
  .onboard-x:hover { color: var(--text); }
  .onboard-steps { display: grid; gap: 8px; }
  .onboard-step {
    display: flex; gap: 10px; align-items: flex-start; text-align: left; width: 100%;
    background: var(--bg-secondary); border: 1px solid transparent;
    box-shadow: var(--neu-out-sm);
    border-radius: var(--radius-sm); padding: 9px 12px; cursor: pointer;
    color: var(--fg);
    transition: box-shadow var(--motion-fast) var(--ease-out), transform var(--motion-fast) var(--ease-out), border-color var(--motion-fast);
  }
  .onboard-step:hover { border-color: var(--accent-dim); }
  .onboard-step:active { transform: scale(.99); box-shadow: var(--neu-in); }
  .onboard-step.done { box-shadow: var(--neu-in); background: var(--bg-input); }
  .onboard-step i {
    flex: 0 0 20px; height: 20px; border-radius: 50%; font-style: normal; font-size: 12px;
    display: grid; place-items: center; background: var(--accent, #007AFF); color: #fff; font-weight: 700;
  }
  .onboard-step.done i { background: #1dd1a1; }
  .onboard-step span { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .onboard-step b { font-size: 13.5px; }
  .onboard-step em { font-style: normal; font-size: 12.5px; color: var(--fg-mute, #6b7280); line-height: 1.5; }
  .onboard-step.done b { opacity: .65; }
  .onboard-foot { margin-top: 8px; font-size: 12.5px; color: var(--fg-mute, #6b7280); display: flex; align-items: center; gap: 10px; }

  .tcard {
    flex: 1;
    background: var(--bg-card);
    border: none;
    border-radius: var(--radius-lg);
    box-shadow: var(--neu-out);
    padding: 10px 12px;
    text-align: center;
    min-width: 0;
  }
  /* v5.8.24 立体化: 大数字 tabular-nums + 凸起卡片 */
  .tcard-num { font-size: 20px; font-weight: 700; color: var(--text); line-height: 1.1; font-variant-numeric: tabular-nums; letter-spacing: -.3px; }
  .tcard-unit { font-size: 13px; font-weight: 600; color: var(--text-2); margin-left: 2px; }
  .tcard-label { font-size: 12px; font-weight: 600; color: var(--text-2); margin-top: 6px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  /* 老板 9/10 重构: 卡内小字分解 (原独立卡片降级), 减卡片数不减信息 */
  .tcard-sub { font-size: 11px; color: var(--text-hint); margin-top: 3px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }

  /* 老板 9/10 重构: 状态横幅右侧额度芯片 (替代原独立 quota-btn 大按钮) */
  .quota-chip {
    flex-shrink: 0;
    border: none; background: linear-gradient(180deg, var(--surface-2), var(--bg-button-secondary)); color: var(--text-2);
    border-radius: 999px; padding: 4px 11px; font-size: 11.5px; font-weight: 600; cursor: pointer;
    box-shadow: var(--neu-out-sm); white-space: nowrap;
  }
  .quota-chip:hover { color: var(--text); }
  .quota-chip:active { box-shadow: var(--neu-in); }

  /* 2026-12-04 老板令: 人工接待软件内小弹窗 — 右上角浮出, 红边醒目, 12s 自动收起 */
  .manual-toast {
    position: fixed; top: 14px; right: 14px; z-index: 9600;
    background: var(--bg-card, #fff);
    border: 1.5px solid var(--danger, #e5484d);
    border-radius: 12px;
    padding: 12px 14px;
    width: 300px; max-width: calc(100vw - 28px);
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.25);
    box-sizing: border-box;
  }
  .manual-toast-title {
    font-size: 13.5px; font-weight: 700; color: var(--danger, #e5484d);
    margin-bottom: 6px;
  }
  .manual-toast-body {
    font-size: 12px; color: var(--text-2, #555);
    margin-bottom: 10px;
    word-break: break-all;
    display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
  }
  .manual-toast-btns {
    display: flex; align-items: center; gap: 8px; justify-content: flex-end;
  }
  .manual-voice-sw {
    font-size: 11.5px; color: var(--text-3, #888); cursor: pointer;
    display: flex; align-items: center; gap: 4px; margin-right: auto;
    white-space: nowrap;
  }
  /* 2026-12-04 老板令: 恢复托管总结对话框 — 居中模态卡 */
  .resume-overlay {
    position: fixed; inset: 0; z-index: 9700;
    background: rgba(0, 0, 0, 0.45);
    display: flex; align-items: center; justify-content: center;
    padding: 20px;
  }
  .resume-card {
    background: var(--bg-card, #fff);
    border-radius: 14px;
    padding: 18px 18px 14px;
    width: 100%; max-width: 420px;
    box-sizing: border-box;
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.35);
  }
  .resume-title { font-size: 14.5px; font-weight: 700; color: var(--text-primary, #111); margin-bottom: 8px; }
  .resume-hint { font-size: 12px; color: var(--text-secondary, #666); margin-bottom: 10px; line-height: 1.5; }
  .resume-holds {
    background: var(--surface-2, #f6f6f6);
    border-radius: 8px; padding: 8px 10px; margin-bottom: 10px;
    max-height: 110px; overflow-y: auto;
  }
  .resume-holds-title { font-size: 11px; color: var(--text-3, #888); margin-bottom: 4px; }
  .resume-hold-item { font-size: 12px; color: var(--text-2, #555); line-height: 1.5; word-break: break-all; }
  .resume-note {
    width: 100%; box-sizing: border-box;
    border: 1px solid var(--border, #ddd); border-radius: 8px;
    padding: 8px 10px; font-size: 12.5px; line-height: 1.5;
    resize: vertical; margin-bottom: 12px;
    font-family: inherit;
  }
  .resume-btns { display: flex; gap: 10px; justify-content: flex-end; }

  /* 老板 9/10 重构: 待办条 — 有事要老板处理时才出现, 带直达入口 */
  .todo-list { display: flex; flex-direction: column; gap: 6px; margin-bottom: 12px; flex-shrink: 0; }
  .todo-banner {
    display: flex; align-items: center; justify-content: space-between; gap: 10px;
    padding: 9px 14px;
    background: var(--warn-dim, rgba(255,170,0,.08)); border: 1px solid color-mix(in srgb, var(--warn) 35%, transparent);
    border-radius: var(--radius-sm); font-size: 13px; color: var(--warn);
  }
  /* v5.9.31 (老板 9/24 截图: "重新检查"被挤成竖排贴出窗外): 文字列可伸缩, 按钮永不压缩 */
  .todo-banner > span { flex: 1; min-width: 0; }
  .todo-banner > button { flex-shrink: 0; white-space: nowrap; }
  .todo-banner.red {
    background: var(--danger-dim); border-color: color-mix(in srgb, var(--danger) 40%, transparent);
    color: var(--danger); font-weight: 600;
  }

  /* 老板 9/10 定稿: 消息处理记录分组卡 — 一次消息一张卡, 完整过程步骤 + 语义色结果行 */
  /* v5.8.24 立体化: 分组卡嵌在凸起的 .flow 里, 用凹槽 (inset) 表达层级 */
  .flow-group {
    border: none; border-radius: var(--radius-sm);
    background: var(--bg-secondary); box-shadow: var(--neu-in);
    padding: 8px 12px 9px; margin-bottom: 8px;
  }
  .flow-group-head { font-size: 12px; font-weight: 600; color: var(--text-2); margin-bottom: 5px; }
  .flow-line { display: flex; align-items: baseline; gap: 6px; font-size: 12px; color: var(--text-2); padding: 2.5px 0; min-width: 0; }
  .flow-line-prefix { color: var(--text-3); flex-shrink: 0; width: 10px; text-align: center; }
  .flow-line-dot { width: 7px; height: 7px; border-radius: 50%; flex-shrink: 0; align-self: center; background: var(--status-idle); }
  .flow-line-dot.dot-kind-success { background: var(--status-ok); }
  .flow-line-dot.dot-kind-working { background: var(--brand); }
  .flow-line-dot.dot-kind-warn { background: var(--status-warn); }
  .flow-line-dot.dot-kind-error { background: var(--status-err); }
  .flow-line-dot.pulse { animation: pulse 1s infinite; }
  .flow-line.result { color: var(--text); font-weight: 600; }
  .flow-line .flow-stage { color: var(--text-3); flex-shrink: 0; }
  .flow-line .flow-text { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  /* 老板 9/10 重构: 首页一行小注 (画像空态等), 替代整块 empty 卡 */
  .home-hintline { font-size: 12px; color: var(--text-3); text-align: center; padding: 10px 0; }

  /* A41: KB 命中热力图 */
  .heat-list { display: flex; flex-direction: column; gap: 5px; }
  .heat-row { display: flex; align-items: center; gap: 8px; font-size: 12px; }
  .heat-rank { width: 18px; text-align: right; color: var(--text-3); font-weight: 600; flex-shrink: 0; }
  .heat-bar-wrap { flex: 1; position: relative; height: 20px; background: var(--hover-bg); border-radius: 4px; overflow: hidden; min-width: 0; }
  .heat-bar { position: absolute; left: 0; top: 0; bottom: 0; background: color-mix(in srgb, var(--accent, #3b82f6) 30%, transparent); border-radius: 4px; }
  .heat-q { position: relative; line-height: 20px; padding-left: 6px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; display: block; color: var(--text); }
  .heat-count { flex-shrink: 0; color: var(--text-2); font-weight: 600; font-size: 11px; }

  .kb-toggle {
    display: inline-flex; align-items: center; gap: 4px;
    font-size: 11px; color: var(--text-2); cursor: pointer; user-select: none;
    padding: 2px 6px; border-radius: 4px;
  }
  .kb-toggle:hover { background: var(--surface-2); }
  .kb-toggle input { margin: 0; width: 14px; height: 14px; cursor: pointer; }
  .empty-sm { color: var(--text-3); font-size: 12px; padding: 8px 0; text-align: center; }

  /* 行业套包卡片: 条目数/人设标注 (与 contacts-section 内同名 class 的样式保持一致) */
  .card-meta { font-size: 11px; color: var(--text-hint); margin-top: 6px; }
  /* v5.9.30 联系人回复策略胶囊 + 事件流就地修复 (老板令: 白名单在卡片上一键设, 拦截提示带出口) */
  .reply-strategy { display: flex; align-items: center; gap: 6px; margin-top: 8px; flex-wrap: wrap; }
  .rs-pill { font-size: 12px; padding: 3px 10px; border-radius: 999px; border: 1px solid var(--border, #d6d2cb); background: transparent; color: var(--text-2, #6b675f); cursor: pointer; }
  .rs-pill:hover { border-color: var(--accent, #b98a4b); color: var(--text, #3d3a34); }
  .rs-pill.rs-on { background: var(--ok-bg, #e8f6ec); border-color: var(--ok, #2e9e5b); color: var(--ok, #2e9e5b); font-weight: 600; }
  .rs-pill.rs-block { background: var(--danger-bg, #fdecec); border-color: var(--danger, #c0392b); color: var(--danger, #c0392b); font-weight: 600; }
  .rs-none { font-size: 11px; color: var(--text-hint, #9b968d); }
  .flow-fix { display: flex; align-items: center; gap: 6px; margin: 4px 0 2px 18px; padding: 5px 8px; background: var(--hover, #faf8f5); border-radius: 6px; }
  .flow-fix-hint { font-size: 12px; color: var(--text-2, #6b675f); }

  /* 名单 */
  .row { display: flex; gap: 8px; align-items: center; margin-bottom: 12px; }
  input {
    flex: 1; padding: 8px 12px; border: 1px solid var(--border); border-radius: var(--radius-sm);
    font-size: 14px; font-family: var(--font); outline: none;
  }
  input:focus { border-color: var(--wx-green); }
  .list-item {
    display: flex; justify-content: space-between; align-items: center;
    background: var(--card); padding: 10px 14px; border-radius: var(--radius-sm); margin-bottom: 8px;
  }

  /* 12-07 老板令「改时看到整段原文直接改」: CSV 蒸馏卡的原文对话只读上下文块 */
  .fact-dialog {
    white-space: pre-wrap; word-break: break-word;
    background: var(--bg-subtle, #f7f8fa);
    border-left: 3px solid var(--border-accent, var(--accent, #3b82f6));
    padding: 8px 12px; border-radius: 0 var(--radius-sm, 6px) var(--radius-sm, 6px) 0;
    font-size: 12px; line-height: 1.7; color: var(--fg-mute, #6b7280);
    max-height: 260px; overflow-y: auto;
  }

  /* 设置 */
  .setting-row { display: flex; align-items: center; gap: 12px; justify-content: space-between; padding: 8px 0; }
  .setting-row span:first-child { font-weight: 500; }
  .toggle {
    padding: 4px 14px; border-radius: 20px; border: none; cursor: pointer; font-size: 12px;
    background: var(--status-idle); color: #fff;
  }
  .toggle.on { background: var(--wx-green); }
  .mode-card-row { flex-direction: column; align-items: stretch; gap: 8px; }
  .mode-card-head { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  .mode-seg {
    display: inline-flex; gap: 4px; padding: 3px;
    background: var(--bg-secondary); border: 1px solid var(--border); border-radius: var(--radius-sm);
  }
  .mode-seg-btn {
    display: inline-flex; align-items: center; gap: 5px;
    padding: 5px 12px; border: none; border-radius: 6px; cursor: pointer;
    font-size: 12.5px; font-family: var(--font); font-weight: 500;
    background: transparent; color: var(--text-2); transition: all .15s ease;
    white-space: nowrap;
  }
  .mode-seg-btn:hover { color: var(--text); }
  .mode-seg-btn.active {
    background: var(--wx-green); color: #fff; font-weight: 600;
    box-shadow: 0 1px 4px rgba(0, 0, 0, 0.12);
  }
  .mode-seg-tag {
    font-size: 10px; padding: 1px 5px; border-radius: 999px;
    background: rgba(0, 0, 0, 0.08); color: inherit; font-weight: 500;
  }
  .mode-seg-btn.active .mode-seg-tag { background: rgba(255, 255, 255, 0.22); }

  /* 底部导航 */
  .bottom-nav {
    display: flex; background: var(--card); border-top: 1px solid var(--border); padding: 6px 0 8px;
  }
  .bottom-nav button {
    flex: 1; display: flex; flex-direction: column; align-items: center; gap: 2px;
    background: none; border: none; cursor: pointer; font-family: var(--font);
    font-size: 11px; color: var(--text-3); padding: 6px 0;
  }
  .bottom-nav button.active { color: var(--wx-green); }
  .bottom-nav button:hover { color: var(--text-2); }

  /* X 关闭确认弹窗 (老板 8/25 12:33+ 拍板) */
  .close-overlay {
    position: fixed; inset: 0; background: rgba(0, 0, 0, 0.45);
    display: flex; align-items: center; justify-content: center;
    z-index: 10000; /* 修复 8/26: 必须 > auth-overlay(9999), 否则登录页点 X 弹窗被盖住关不了 */
  }
  .close-dialog {
    background: var(--card); border-radius: 12px; padding: 24px;
    width: 360px; max-width: 90vw; box-shadow: 0 8px 32px rgba(0, 0, 0, 0.2);
    display: flex; flex-direction: column; gap: 14px;
  }
  .close-title { font-size: 16px; font-weight: 600; color: var(--text-1); }
  .close-text { font-size: 13px; color: var(--text-2); line-height: 1.5; }
  .close-remember {
    display: flex; align-items: center; gap: 8px; font-size: 13px;
    color: var(--text-2); cursor: pointer; user-select: none;
  }
  .close-actions { display: flex; gap: 12px; margin-top: 4px; }
  .close-btn { flex: 1; }

  /* ── v5.9.0 (老板 9/16 拍板): 「录制我的声音」弹窗 ── */
  .voice-dlg { width: 460px; max-width: 94vw; }
  .voice-mic-row { display: flex; align-items: center; gap: 8px; }
  .voice-mic-row select {
    flex: 1; min-width: 0; font-size: 13px; padding: 6px 8px;
    border: none; border-radius: var(--radius-sm);
    background: var(--bg-secondary); box-shadow: var(--neu-in); color: var(--text-1);
  }
  .voice-script {
    font-size: 13px; line-height: 1.65; color: var(--text-1);
    background: var(--bg-secondary); box-shadow: var(--neu-in);
    border-radius: var(--radius-sm); padding: 10px 12px; max-height: 110px; overflow-y: auto;
  }
  .voice-meter { display: flex; align-items: center; gap: 10px; }
  .voice-meter-track {
    flex: 1; height: 18px; border-radius: 9px; overflow: hidden;
    background: var(--bg-secondary); box-shadow: var(--neu-in);
  }
  /* 音量条: 填充宽度由实时电平驱动, 颜色由后端判定驱动 (两处标准同源) */
  .voice-meter-track i { display: block; height: 100%; border-radius: 9px; transition: width 80ms linear; }
  .voice-live { font-size: 13px; font-weight: 600; min-height: 20px; }
  .voice-count { font-size: 13px; color: var(--text-2); text-align: center; }
  .voice-report {
    background: var(--bg-secondary); box-shadow: var(--neu-in);
    border-radius: var(--radius-sm); padding: 10px 12px;
    display: flex; flex-direction: column; gap: 6px;
  }
  .voice-report-row { display: flex; justify-content: space-between; font-size: 13px; color: var(--text-2); }
  .voice-err { font-size: 13px; color: #d64545; line-height: 1.5; }
  .voice-alt {
    border-top: 1px solid var(--border-color); padding-top: 12px;
    display: flex; flex-direction: column; gap: 6px; align-items: flex-start;
  }
  .voice-alt-title { font-size: 13px; font-weight: 600; color: var(--text-1); }

  /* v3.1 老板 8/28 拍"完整全部执行并检验": 联系人画像样式 */
  /* v5.4.4 (老板 8/29 13:56+ 拍板): max-height 280→180, 一屏内完整可见 (与 .flow-profile 主规则一致) */
  .flow-profile { max-height: 180px; overflow-y: auto; }
  .profile-count { color: var(--text-hint); font-size: 12px; font-weight: normal; margin-left: 6px; }
  .profile-row {
    padding: 10px 12px;
    border-bottom: 1px solid var(--border-color);
    cursor: pointer;
    transition: background 0.15s;
  }
  .profile-row:hover { background: var(--hover-bg); }
  .profile-row:last-child { border-bottom: none; }
  .profile-info { display: flex; align-items: center; gap: 8px; margin-bottom: 4px; }
  .profile-name { font-weight: 600; font-size: 14px; }
  .profile-count-tag {
    background: var(--brand-500);
    color: #fff;
    border-radius: 10px;
    padding: 1px 8px;
    font-size: 11px;
  }
  .profile-preview { font-size: 13px; color: var(--text-secondary); line-height: 1.5; }
  .profile-supplement { font-size: 12px; color: var(--text-hint); margin-top: 4px; }
  .profile-section-label { font-size: 12px; font-weight: 600; color: var(--text-hint); margin-bottom: 6px; }
  .profile-ai-box {
    background: var(--bg-secondary);
    border-radius: 6px;
    padding: 10px;
    font-size: 13px;
    line-height: 1.6;
    color: var(--text-primary);
    max-height: 150px;
    overflow-y: auto;
    white-space: pre-wrap;
  }

  /* v3.1: 自定义人设卡片编辑/删除按钮 */
  .card-inner {
    background: transparent;
    border: none;
    cursor: pointer;
    width: 100%;
    padding: 0;
    color: inherit;
  }
  .card-actions {
    display: flex;
    gap: 6px;
    padding: 6px 12px 12px;
  }

  /* 帮助弹窗 (老板 8/27 02:30+ 拍板: P0 轻量变更) */
  .help-overlay {
    position: fixed; inset: 0; z-index: 10001;
    background: rgba(0, 0, 0, 0.5);
    display: flex; align-items: center; justify-content: center;
    padding: 20px;
  }
  .help-dialog {
    background: var(--bg-card, #fff);
    border-radius: 12px;
    width: 100%; max-width: 560px; max-height: 80vh;
    display: flex; flex-direction: column;
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.3);
  }
  .help-header {
    display: flex; align-items: center; justify-content: space-between;
    padding: 16px 20px;
    border-bottom: 1px solid var(--border-color, #e5e7eb);
  }
  .help-title {
    font-size: 16px; font-weight: 600;
    color: var(--text-primary, #111);
  }
  .help-close {
    background: transparent; border: none;
    font-size: 24px; line-height: 1;
    color: var(--text-secondary, #666);
    cursor: pointer; padding: 0; width: 28px; height: 28px;
    display: flex; align-items: center; justify-content: center;
    border-radius: 6px;
  }
  .help-close:hover { background: var(--bg-hover, #f3f4f6); }
  .help-body {
    padding: 20px;
    overflow-y: auto;
    font-size: 14px;
    line-height: 1.7;
    color: var(--text-primary, #111);
  }
  .help-body h3 {
    font-size: 15px; font-weight: 600;
    margin: 16px 0 8px;
    color: var(--brand-500, var(--accent));
  }
  .help-body h3:first-child { margin-top: 0; }
  .help-body ol, .help-body ul {
    margin: 8px 0;
    padding-left: 20px;
  }
  .help-body li { margin: 4px 0; }
  .help-body kbd {
    background: var(--bg-input, #f3f4f6);
    border: 1px solid var(--border-color, #e5e7eb);
    border-radius: 4px;
    padding: 2px 6px;
    font-size: 12px;
    font-family: ui-monospace, monospace;
  }
  .help-body strong { color: var(--text-primary, #111); font-weight: 600; }
  .help-body p { margin: 8px 0; }

  /* 帮助弹窗 8 章节版新增层级 */
  .help-lead {
    font-size: 13px;
    color: var(--text-secondary, #666);
    margin: 0 0 12px;
    padding: 10px 12px;
    background: var(--bg-input, #f3f4f6);
    border-radius: 6px;
    border-left: 3px solid var(--brand-500, var(--accent));
  }
  .help-h2 {
    font-size: 16px !important;
    font-weight: 700 !important;
    margin: 24px 0 10px !important;
    color: var(--text-primary, #111) !important;
    padding-bottom: 6px;
    border-bottom: 2px solid var(--brand-500, var(--accent));
  }
  .help-h2:first-of-type { margin-top: 0 !important; }
  .help-h3 {
    font-size: 14px !important;
    font-weight: 600 !important;
    margin: 16px 0 6px !important;
    color: var(--text-primary, #111) !important;
  }
  .help-hr {
    border: none;
    border-top: 1px dashed var(--border-color, #e5e7eb);
    margin: 20px 0;
  }
  .help-warn {
    font-size: 13px;
    color: var(--text-primary, #111);
    margin: 0 0 12px;
    padding: 10px 12px;
    background: var(--warn-dim);
    border-radius: 6px;
    border-left: 3px solid var(--warn);
    font-weight: 500;
  }
  .help-foot {
    text-align: center;
    color: var(--text-secondary, #666);
    font-size: 12px;
    margin-top: 20px;
  }

  /* ============================================================
     v5.5 「深空监控台」(老板 8/31 01:26 拍板)
     前台面板 380x640 + 后台管理窗口 + 现代光感皮肤
     ============================================================ */

  /* ---- 全局背景光斑 (双窗口通用) ---- */
  :global(body) {
    background: var(--brand-soft-glow), var(--bg);
  }

  /* ═══════════ 后台管理窗口 (side-nav + content) ═══════════ */
  main.manager-root { max-width: none; display: block; height: 100vh; overflow: hidden; }
  .mgr-body {
    display: grid; grid-template-columns: 156px 1fr;     /* v5.6 紧凑: 188→156 */
    height: calc(100vh - var(--topbar-h, 40px)); overflow: hidden;
    transition: grid-template-columns var(--motion-base) var(--ease-out);
  }
  /* v5.7: 侧栏折叠 (老板 11:23 拍板: 完全消失) */
  .mgr-body.collapsed { grid-template-columns: 0 1fr; }
  .mgr-body.collapsed .side-nav { padding: 0; border-right: none; pointer-events: none; opacity: 0; }
  .side-nav {
    padding: 8px 6px; border-right: 1px solid var(--border);   /* v5.6 紧凑: 14/10→8/6 */
    background: color-mix(in srgb, var(--card) 40%, transparent);
    display: flex; flex-direction: column; gap: 1px; overflow-y: auto;
  }
  .side-nav button {
    position: relative; display: flex; align-items: center; gap: 8px;
    height: 30px; padding: 0 10px; border-radius: 7px;          /* v5.6 紧凑: 36→30, 12→10 */
    color: var(--text-2); font-size: 12px; cursor: pointer;     /* v5.6 紧凑: 13→12 */
    border: none; background: transparent; text-align: left; font-family: var(--font);
    transition: background var(--motion-fast), color var(--motion-fast);
  }
  .side-nav button:hover { background: var(--surface-2); color: var(--fg); }
  /* v5.8.24 立体化: 选中项 = 凸起小药丸 + 保留左侧光条 */
  .side-nav button.active {
    color: var(--accent); font-weight: 600;
    background: linear-gradient(180deg, var(--surface-2), var(--bg-button-secondary));
    box-shadow: var(--neu-out-sm);
  }
  .side-nav button.active::before {
    content: ""; position: absolute; left: -6px; top: 6px; bottom: 6px; width: 3px;
    border-radius: 0 3px 3px 0;
    background: linear-gradient(180deg, var(--accent), var(--accent-2));
    box-shadow: 0 0 10px var(--accent-glow);
  }
  .side-nav-sep { height: 1px; background: var(--border-soft); margin: 6px 4px; }
  /* v5.14 (老板 8/31 16:56+ 拍板): 素材丢失卡片样式 */
  .card-missing { opacity: 0.7; border: 1px dashed var(--warn, #ff8c00) !important; }
  .card-missing .card-icon { color: var(--warn, #ff8c00); }
  .card-warn { font-size: 11.5px; color: var(--warn, #ff8c00); margin: 4px 0; padding: 4px 6px; background: rgba(255, 140, 0, 0.08); border-radius: 4px; }
  .side-nav-minor { font-size: 11.5px !important; color: var(--text-3) !important; }   /* v5.6: 12.5→11.5 */
  .side-nav-highlight { color: var(--warn) !important; }
  .mgr-content { overflow-y: auto; padding: 0; }
  /* v5.18 (老板 18:35+ 拍板): 减小底部宽边 — section padding 14/16→10/12 */
  .mgr-content section { height: auto; padding: 10px 12px; }

  /* topbar 玻璃化 (manager) */
  main.manager-root .topbar {
    background: color-mix(in srgb, var(--card) 72%, transparent);
    backdrop-filter: blur(18px) saturate(1.4);
    -webkit-backdrop-filter: blur(18px) saturate(1.4);
    border-bottom: 1px solid var(--border);
  }
  .topbar .dot { width: 8px; height: 8px; border-radius: 50%; display: inline-block; }
  .topbar .dot.ok { background: var(--success); box-shadow: 0 0 8px var(--success-dim); }
  .topbar .dot.off { background: var(--status-idle); }

  /* ---- v3 卡片/按钮/输入 皮肤覆盖 (后置覆盖旧规则) ---- */
  /* v5.8.24: .btn-* 皮肤覆盖整块删除 —— 按钮唯一真身已上移到统一按钮体系。
     卡片: 立体凸起 (同色面 + 双向光影), 无边框靠光影造体积 */
  /* 12-02 三合一：.status-banner 已并入顶栏，死类从共享选择器摘除 */
  .card, .rule-card, .flow, .status-bar, .kb-item, .list-item,
  .account-detail, .account-status-card, .kb-add-card, .help-dialog, .close-dialog, .qr-card {
    background: var(--card);
    border: none;
    box-shadow: var(--neu-out);
    border-radius: var(--radius-lg);
  }
  .card.active { box-shadow: var(--neu-out), 0 0 0 2px var(--accent-dim); }
  .card:hover { box-shadow: var(--neu-out); }

  input:focus { border-color: var(--accent) !important; }
  input {
    background: var(--bg-input); color: var(--fg);
    border: 1px solid var(--border-soft) !important;
    border-radius: var(--radius-sm) !important;
    box-shadow: var(--neu-in);
  }
  textarea {
    background: var(--bg-input); color: var(--fg);
    border: 1px solid var(--border-soft);
    box-shadow: var(--neu-in);
  }
  .rule-input {
    background: var(--bg-input) !important; color: var(--fg) !important;
    border: 1px solid var(--border) !important;
  }
  .rule-input:focus { border-color: var(--accent) !important; }

  /* 统计条/事件流 mono */
  .flow-time { font-family: var(--font-mono); font-variant-numeric: tabular-nums; }
  .skip-stats { font-family: var(--font-mono); font-variant-numeric: tabular-nums; }

  /* auth 登录卡 (深色适配) */
  .auth-overlay {
    background:
      radial-gradient(800px 400px at 20% -10%, var(--accent-glow), transparent 60%),
      var(--bg);
  }
  .auth-card {
    background: var(--card);
    border: 1px solid var(--border);
    box-shadow: 0 30px 80px rgba(0,0,0,.5), inset 0 1px 0 rgba(255,255,255,.05);
  }
  .auth-logo h1 { color: var(--fg); }
  .auth-sub, .auth-field label, .auth-switch, .auth-footer { color: var(--text-2); }
  .auth-title { color: var(--fg); }
  .auth-field input {
    background: var(--bg-input); color: var(--fg);
    border: 1px solid var(--border);
  }
  .auth-field input:focus { border-color: var(--accent); }
  .auth-remember { color: var(--text-2); }
  .auth-btn { background: var(--bg-button-secondary); color: var(--fg); }
  .auth-btn.primary {
    background: linear-gradient(180deg, var(--accent), var(--accent-active));
    color: var(--accent-on);
    box-shadow: 0 2px 12px var(--accent-glow);
  }
  .auth-switch a, .auth-forgot a { color: var(--accent); }
  .auth-note { color: var(--success); }
  .auth-err { color: var(--danger); }
  .auth-note.subtle { color: var(--text-3); }
  .sms-btn {
    background: var(--bg-button-secondary); color: var(--fg);
    border: 1px solid var(--border);
  }

  /* 登录页 V logo 换渐变色 (旧 #00A0C0 → token) */
  /* v5.8.15 (老板 9/14 抓出"主页图标不对"): 这条原来还带 `.brand :global(svg path)`。
     那是 .brand 里还挂着产品 logo 图标的年代留下的; 现在 .brand 里只有"主页"按钮,
     而按钮 active 态底色就是 var(--accent) —— 该规则把房子主体的 path 描边也刷成品牌色,
     品牌色画在品牌色底上 = 看不见, 只剩未被命中的门(polyline)白描边 → 顶栏图标成一个小拱形。
     图标本就该跟按钮文字同色 (active 白 / idle 品牌色), 交给 currentColor, 故删掉 .brand 段。 */
  .auth-logo :global(svg path) { stroke: var(--accent); }

  /* 帮助/弹窗深色适配 */
  .help-body { color: var(--fg); }
  .help-title, .help-body strong, .help-h3, .help-h2 { color: var(--fg); }
  .help-body h3 { color: var(--accent); }
  .help-lead { background: var(--surface-2); color: var(--text-2); border-left: 3px solid var(--accent); }
  .help-h2 { border-bottom: 2px solid var(--accent-dim); }
  .help-warn { background: var(--warn-dim); border-left: 3px solid var(--warn); color: var(--fg); }
  .help-close { color: var(--text-2); }
  .help-close:hover { background: var(--surface-2); }
  .profile-ai-box { background: var(--bg-secondary); color: var(--fg); }
  .close-title, .close-text { color: var(--fg); }
  .close-text { color: var(--text-2); }
  .profile-name { color: var(--fg); }
  .profile-preview { color: var(--text-2); }
  .profile-count-tag { background: var(--accent-dim); color: var(--accent); }
  .account-row span:last-child { color: var(--fg); }
  .account-label { color: var(--text-2); }
  .account-status-desc { color: var(--text-2); }
  .account-status-desc strong { color: var(--fg); }
  .account-status-inactive .account-status-title { color: var(--warn); }
  .account-status-active .account-status-title { color: var(--success); }
  .account-status-inactive { background: var(--warn-dim); border-color: color-mix(in srgb, var(--warn) 35%, transparent); }
  .account-status-active { background: var(--success-dim); border-color: color-mix(in srgb, var(--success) 35%, transparent); }
  .ok-text { color: var(--success) !important; }
  .license-banner { background: var(--warn-dim); border: 1px solid color-mix(in srgb, var(--warn) 35%, transparent); color: var(--warn); }
  .license-banner-text strong { color: var(--warn); }

  /* 计划卡 — v5.8.24 立体化: 凸起, 选中加品牌描边圈 */
  .plan-card {
    background: var(--card-grad), var(--card); border: 2px solid transparent;
    box-shadow: var(--neu-out); border-radius: var(--radius-lg);
    transition: transform var(--motion-fast) var(--ease-out), box-shadow var(--motion-fast) var(--ease-out), border-color var(--motion-fast);
  }
  .plan-card:hover { transform: translateY(-1px); }
  .plan-card.selected { border-color: var(--accent); box-shadow: var(--neu-out), 0 0 0 3px var(--accent-dim); }
  .plan-price { color: var(--accent); }
  .highlight { color: var(--accent); }

  /* 主题切换按钮 */
  .theme-btn.active { background: var(--accent); color: var(--accent-on); border-color: var(--accent); }
  .toggle.on { background: var(--success); }
  /* v5.9.11 (客户实报"开关灰着点不动, 以为软件坏了"): 置灰态必须一眼看出"是禁用不是关闭"。
     旧版没有 :disabled 样式 → 浏览器只做轻微灰化, 客户把灰掉的绿色"开"看成"关",
     又怎么点都没反应 → 判定软件故障。这里显式降低不透明度 + 禁止指针 + 去掉悬停手型,
     并把视觉与旁边那句"为什么点不动"的说明对齐。 */
  .toggle:disabled, .btn:disabled {
    opacity: .45;
    cursor: not-allowed;
    filter: grayscale(.5);
  }

  /* 徽章 */
  .badge-account-btn { border-radius: var(--radius-pill); }
  .badge-account-btn.badge-active {
    background: var(--success-dim); color: var(--success);
    border-color: color-mix(in srgb, var(--success) 40%, transparent);
  }
  .badge-account-btn.badge-active:hover { background: var(--success); color: #fff; }
  .badge-account-btn.badge-inactive {
    background: var(--warn-dim); color: var(--warn);
    border-color: color-mix(in srgb, var(--warn) 40%, transparent);
  }
  .badge-account-btn.badge-inactive:hover { background: var(--warn); color: #fff; }
  /* v5.6.0 (老板 9/6 拍板): 到期前提醒 — 已激活但剩余 ≤3 天时账号按钮转琥珀色。
     双类 .badge-active.badge-soon 提优先级压过 badge-active 及其 hover; 主页不放横幅 (遵 8/28 拍板) */
  .badge-account-btn.badge-active.badge-soon {
    background: var(--warn-dim); color: var(--warn);
    border-color: color-mix(in srgb, var(--warn) 40%, transparent);
  }
  .badge-account-btn.badge-active.badge-soon:hover { background: var(--warn); color: #fff; }

  /* 状态灯 (呼吸) */
  .status-dot.kind-working, .dot.kind-working { background: var(--accent); animation: pulse 1s infinite; }
  .status-dot.kind-success, .dot.kind-success { background: var(--success); box-shadow: 0 0 8px var(--success-dim); }
  .status-dot.kind-error, .dot.kind-error { background: var(--danger); }
  .status-dot.kind-warn, .dot.kind-warn { background: var(--warn); }

  /* reduced-motion 兜底 (P0 动效红线) */
  @media (prefers-reduced-motion: reduce) {
    .p-status.run .dot, .p-flow-h .live .dot, .status-dot.kind-working, .dot.kind-working {
      animation: none !important;
    }
    .p-ev { animation: none !important; }
  }

  /* M2 额度/套餐 */
  .quota-banner { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; padding: 10px 12px; margin-bottom: 10px; border: 1px solid color-mix(in srgb, var(--warn) 40%, transparent); background: var(--warn-dim); border-radius: var(--radius-sm); font-size: 13px; }
  .quota-banner.blocked { border-color: color-mix(in srgb, var(--danger) 40%, transparent); background: var(--danger-dim); }
  .quota-mini { font-size: 12px; padding: 6px 10px; border: 1px solid color-mix(in srgb, var(--danger) 45%, transparent); background: var(--danger-dim); border-radius: var(--radius-sm); margin-bottom: 10px; display: flex; gap: 10px; align-items: center; }
  .quota-line { font-size: 12px; opacity: 0.75; margin: 4px 0 10px; }

  /* 老板 9/6: 额度详情面板 (旧 quota-btn 独立大按钮已被 quota-chip 替代, 死样式删除) */
  .quota-panel-mask {
    position: fixed; inset: 0; z-index: 10002;
    background: rgba(0, 0, 0, 0.45);
    display: flex; align-items: center; justify-content: center;
  }
  /* v5.8.24 立体化 + 深色适配: 弹窗用 token 卡面 + 双向光影 */
  .quota-panel {
    background: var(--card); border-radius: var(--radius-lg); padding: 16px 18px;
    width: min(420px, 88vw); max-height: 80vh; overflow: auto;
    box-shadow: 0 24px 70px rgba(0, 0, 0, .35), var(--neu-out);
    font-size: 13px;
  }
  .quota-panel-head {
    display: flex; align-items: center; justify-content: space-between;
    font-size: 15px; font-weight: 700; margin-bottom: 12px;
  }
  .quota-panel-close {
    border: none; background: var(--surface-2); color: var(--text-2);
    width: 26px; height: 26px; border-radius: var(--radius-sm); cursor: pointer; font-size: 16px;
    box-shadow: var(--neu-out-sm);
  }
  .quota-panel-close:active { box-shadow: var(--neu-in); }
  .quota-cloud, .quota-local {
    background: var(--bg-secondary); border: none; box-shadow: var(--neu-in); border-radius: var(--radius-sm);
    padding: 10px 12px; margin-bottom: 10px;
  }
  .quota-cloud { background: color-mix(in srgb, var(--success) 8%, var(--bg-secondary)); }
  .quota-cloud-tag { font-size: 11px; color: var(--text-3); margin-bottom: 6px; }
  .quota-cloud .quota-cloud-tag { color: var(--success); }
  .quota-cloud-tier { font-size: 14px; font-weight: 700; color: var(--success); margin-bottom: 6px; }
  .quota-row { display: flex; justify-content: space-between; padding: 3px 0; }
  .quota-cap-hint { font-size: 11px; font-weight: 400; color: #6b7280; margin-left: 4px; }
  .quota-bar {
    height: 6px; background: var(--bg-input); border-radius: 3px; overflow: hidden; margin: 6px 0 2px;
    box-shadow: var(--neu-in);
  }
  .quota-bar i { display: block; height: 100%; background: var(--success); border-radius: 3px; }
  .quota-panel-hint { color: var(--text-3); padding: 6px 0; }
  .dl-bar {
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

  .quota-retry {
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

  .quota-panel-err { color: var(--danger); }
  .quota-panel-foot { font-size: 11px; color: var(--text-3); margin-top: 4px; }
  .quota-panel-foot a { color: var(--success); text-decoration: none; font-weight: 600; }
  /* v5.8.24 立体化: 加油包横条凸起 */
  .quota-pack { display: flex; gap: 10px; align-items: center; justify-content: space-between; border: none; background: var(--card); box-shadow: var(--neu-out-sm); border-radius: var(--radius); padding: 10px 14px; margin: 10px 0; flex-wrap: wrap; }
  /* 12-01 定价终令: 加油包数量选择器 (1-99) */
  .pack-qty-picker { display: flex; align-items: center; gap: 6px; }
  .pack-qty-picker .btn { width: 30px; height: 30px; padding: 0; line-height: 1; }
  .pack-qty-input { width: 56px; height: 30px; text-align: center; border: 1px solid var(--border); border-radius: var(--radius-sm); background: var(--card); color: var(--fg); font-size: 14px; }
  .pack-qty-input::-webkit-outer-spin-button, .pack-qty-input::-webkit-inner-spin-button { -webkit-appearance: none; margin: 0; }
  .plan-card.year { position: relative; }
  .plan-card.hot { border-color: #2f6fed; }
  .plan-badge { position: absolute; top: -9px; right: 8px; background: #2f6fed; color: #fff; font-size: 11px; padding: 2px 8px; border-radius: 9px; }
  .plan-faq { margin-top: 12px; font-size: 12px; }
  .plan-faq summary { cursor: pointer; }
  /* 9/28 审计P1: 全局轻提示横幅 (取代原生 alert) */
  .app-toast {
    position: fixed; top: 56px; left: 50%; transform: translateX(-50%);
    z-index: 10000; max-width: 80vw;
    padding: 10px 18px; border-radius: 10px;
    font-size: 13px; font-weight: 600; line-height: 1.5;
    border: 1px solid transparent;
    box-shadow: 0 10px 28px rgba(0, 0, 0, .28);
    pointer-events: none;
  }
  .app-toast-ok { background: rgba(34, 197, 94, .96); color: #fff; border-color: rgba(22, 163, 74, .6); }
  .app-toast-err { background: rgba(239, 68, 68, .96); color: #fff; border-color: rgba(220, 38, 38, .6); }
</style>
