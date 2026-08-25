<script>
  // 生产版 UI v5.3 - 暗色模式 + CURRENT FLOW 时间线 + 统计驾驶舱 + 黑名单 + 群聊 @我
  // 老板 8/25 17:45+ 拍板 v5.3/v5.4 全套升级
  // 校准完全后台自动 (老板 17:45+ 拍板: 从用户视线移除)
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { open } from "@tauri-apps/plugin-dialog";
  import { onMount, onDestroy } from "svelte";
  import Icon from "./icons.svelte";
  import "./styles/tokens.css";

  // ── 核心状态 ──
  let running = $state(false);          // 音频监听是否运行
  let statusKind = $state("idle");      // working/success/warn/error/idle
  let statusText = $state("正在启动...");
  let wechatOk = $state(false);         // 微信已检测
  let lastCalibOk = $state(false);      // 后台静默校准最近一次成功 (UI 不显示)
  let lastCalibAt = $state(0);          // 上次校准时间戳 (用于状态栏小字)
  let wechatPids = $state([]);

  // ── v5.3 CURRENT FLOW 时间线 (老板 8/25 17:45+ 拍板) ──
  // 滚动画: 最近 8 条 bot-status 事件
  let flow = $state([]);  // [{time, kind, text}]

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
  let recent = $state([]);              // [{time, chat, text}]

  // ── 功能页 ──
  let page = $state("home");            // home / persona / kb / media / whitelist / settings
  let personas = $state([]);
  let activePersona = $state(null);
  let kbGeneral = $state([]);
  let kbAuto = $state([]);
  let mediaItems = $state([]);
  let whitelist = $state([]);
  let whitelistInput = $state("");
  // v5.3 黑名单 (老板 17:45+ 拍板)
  let blacklist = $state([]);
  let blacklistInput = $state("");
  // v5.3 我的昵称 (群聊@检测用)
  let myNickname = $state("");
  // v5.3 群聊 @我 toggle
  let groupMentionOnly = $state(false);
  let uploadBusy = $state(false);
  let uploadNote = $state("");

  // ── 设置 ──
  let autoSend = $state(true);
  let settingNote = $state("");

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

  // 状态事件监听 (后端 emit "bot-status")
  async function initStatus() {
    await listen("bot-status", (e) => {
      const ev = e.payload;
      statusKind = (ev.kind || "idle").toLowerCase();
      statusText = ev.text || "";
      // v5.3 CURRENT FLOW 时间线: 滚动画加新事件 (保留 8 条)
      flow = [
        { time: new Date().toLocaleTimeString("zh-CN", { hour12: false }),
          kind: statusKind, text: statusText },
        ...flow
      ].slice(0, 8);
    });

    // 后端 X 点击 → 弹窗让用户选 (老板 8/25 12:33+ 拍板)
    await listen("close-requested-ui", () => {
      closeDialog = true;
    });

    // 后端自动启动音频监控成功 → 同步 running 状态 (老板 8/25 13:28+ 拍 A)
    await listen("audio-auto-started", () => {
      running = true;
      statusKind = "idle";
      statusText = "正在等待消息...";
      // v5.3 FLOW 加一条
      flow = [
        { time: new Date().toLocaleTimeString("zh-CN", { hour12: false }),
          kind: "success", text: "音频监听已启动" },
        ...flow
      ].slice(0, 8);
    });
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
  let authSmsCode = $state("");
  let authBusy = $state(false);
  let authErr = $state("");
  let authNote = $state("");
  let smsCooldown = $state(0);             // 倒计时秒
  let rememberLogin = $state(true);        // 老板 8/26 拍板: 记住账号密码 30天 (默认勾选)
  let rememberDaysLeft = $state(0);        // 距到期天数 (仅显示用)

  // 套餐
  let plans = $state([]);
  let selectedPlan = $state("monthly");
  let orderResult = $state(null);           // {trade_no, url_qrcode, url}
  let showQrDialog = $state(false);
  let payBusy = $state(false);

  async function refreshAccount() {
    try {
      const r = await invoke("auth_account");
      // r 是 wechatbot-auth /api/auth/verify 返回 {code, message, data:{user_id, account}}
      const acct = r?.data?.account ?? r?.account ?? r;
      account = acct;
      if (acct?.active) {
        authed = true;
        authPhone = authPhoneInput;
      }
    } catch (e) {
      // 没登录 = 未鉴权
      authed = false;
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
      authErr = "发送失败: " + e;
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
      const r = await invoke("auth_register", { phone: authPhoneInput, smsCode: authSmsCode, password: authPwdInput });
      authNote = "注册成功! 自动登录中...";
      // v5.3.1 老板 8/26 拍板: 记住账号密码 30天
      await invoke("auth_save_credentials", { phone: authPhoneInput, password: rememberLogin ? authPwdInput : null });
      await refreshAccount();
    } catch (e) {
      authErr = "注册失败: " + e;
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
      authNote = "登录成功!";
      // v5.3.1 老板 8/26 拍板: 记住账号密码 30天
      await invoke("auth_save_credentials", { phone: authPhoneInput, password: rememberLogin ? authPwdInput : null });
      await refreshAccount();
    } catch (e) {
      authErr = "登录失败: " + e;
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
      authPhoneInput = "";
      authPwdInput = "";
      authSmsCode = "";
      authNote = "已退出登录";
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

  async function buyPlan(planId) {
    payBusy = true; authErr = "";
    try {
      const r = await invoke("pay_create_order", { plan: planId });
      orderResult = r?.data ?? r;
      showQrDialog = true;
      // 启动轮询: 每 5 秒检查订单状态
      const tradeNo = orderResult.trade_no;
      const pollTimer = setInterval(async () => {
        try {
          await refreshAccount();
          if (account?.active) {
            clearInterval(pollTimer);
            showQrDialog = false;
            authNote = "支付成功! 套餐已激活";
          }
        } catch (e) { /* ignore */ }
      }, 5000);
    } catch (e) {
      authErr = "下单失败: " + e;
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
          if (s?.phone && !s?.jwt_valid) {
            authNote = "登录已过期, 请重新登录";
          }
        }
      } catch (e) {
        console.error("[auth_status] fail:", e);
        authed = false;
      }
      await loadPlans();
    })();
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
  }

  // 老板 8/25 17:45+ 拍板: 校准按钮完全移除, 用 silentCalibrate 替代 (后台静默)
  // 旧 calibrate() 函数已删除 (用户手动调用版本)

  async function startAudio() {
    try {
      await invoke("audio_start_pids", { pids: wechatPids });
      running = true;
      statusKind = "idle";
      statusText = "正在等待消息...";
    } catch (e) {
      statusKind = "error";
      statusText = "启动失败: " + e;
    }
  }

  async function stopAudio() {
    try {
      await invoke("audio_stop");
      running = false;
      statusKind = "idle";
      statusText = "已停止运行";
    } catch (e) {
      statusKind = "error";
      statusText = "停止失败: " + e;
    }
  }

  async function runNow() {
    try {
      const r = await invoke("run_now");
      statusKind = "working";
      statusText = "正在立即回复...";
      recent = [{ time: new Date().toLocaleTimeString("zh-CN", { hour12: false }), chat: "手动", text: "已触发" }, ...recent].slice(0, 5);
    } catch (e) {
      statusKind = "error";
      statusText = "立即回复失败: " + e;
    }
  }

  async function loadPersonas() {
    personas = await invoke("persona_list");
    activePersona = await invoke("persona_active");
  }

  async function setPersona(id) {
    await invoke("persona_set_active", { id });
    activePersona = await invoke("persona_active");
  }

  async function refreshKb() {
    kbGeneral = await invoke("kb_list");
    kbAuto = await invoke("kb_auto_list");
  }

  async function loadKb() {
    try { await invoke("kb_load", { path: "data/kb_general.json" }); } catch (e) { console.log(e); }
    await refreshKb();
  }

  async function refreshMedia() {
    mediaItems = await invoke("media_list");
  }

  async function uploadMedia() {
    try {
      const sel = await open({ multiple: true });
      if (!sel) return;
      const files = Array.isArray(sel) ? sel : [sel];
      uploadBusy = true;
      uploadNote = "正在学习素材...";
      let ok = 0, errs = [];
      for (const f of files) {
        try {
          await invoke("media_upload", { srcPath: f });
          ok++;
        } catch (e) { errs.push(e); }
      }
      uploadNote = `已学习 ${ok} 个素材` + (errs.length ? `，${errs.length} 个失败` : "");
      uploadBusy = false;
      await refreshMedia();
      await refreshKb();
    } catch (e) { uploadBusy = false; uploadNote = "上传失败: " + e; }
  }

  async function deleteMedia(ref) {
    try { await invoke("media_delete", { sourceRef: ref }); } catch (e) { console.log(e); }
    await refreshMedia();
    await refreshKb();
  }

  async function loadWhitelist() {
    whitelist = await invoke("wl_get");
  }

  async function loadBlacklist() {
    try { blacklist = await invoke("bl_get"); } catch (e) { console.log("[bl] load fail:", e); }
  }

  async function addBlacklist() {
    if (!blacklistInput.trim()) return;
    blacklist = [...blacklist, blacklistInput.trim()];
    blacklistInput = "";
  }

  async function removeBlacklist(name) {
    blacklist = blacklist.filter((b) => b !== name);
  }

  async function saveBlacklist() {
    try {
      await invoke("bl_save", { list: blacklist });
      settingNote = "黑名单已保存";
    } catch (e) { settingNote = "保存失败: " + e; }
  }

  async function addWhitelist() {
    if (!whitelistInput.trim()) return;
    whitelist = [...whitelist, whitelistInput.trim()];
    whitelistInput = "";
  }

  async function removeWhitelist(name) {
    whitelist = whitelist.filter((w) => w !== name);
  }

  async function saveWhitelist() {
    try {
      await invoke("wl_save", { list: whitelist });
      settingNote = "名单已保存";
    } catch (e) { settingNote = "保存失败: " + e; }
  }

  async function saveNickname() {
    try {
      await invoke("set_my_nickname", { nickname: myNickname.trim() });
      settingNote = "昵称已保存";
    } catch (e) { settingNote = "保存失败: " + e; }
  }

  async function testConnect() {
    try {
      await invoke("hello");
      settingNote = "服务已连接";
    } catch (e) { settingNote = "连接失败: " + e; }
  }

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

  // v5.3 快捷键 Ctrl+Enter 立即回复 (老板 17:45+ 拍板)
  function onKeyDown(e) {
    if (e.ctrlKey && e.key === "Enter") {
      e.preventDefault();
      runNow();
    }
  }

  // ── 启动初始化 ──
  $effect(() => {
    initStatus();
    loadPersonas();
    loadKb();
    refreshMedia();
    loadWhitelist();
    loadBlacklist();
    refreshStats();
    // 加载我的昵称
    invoke("get_my_nickname").then(n => { myNickname = n || ""; }).catch(() => {});
    // 启动后台静默校准 (老板 17:45+ 拍板: 完全从用户视线移除, 不显示按钮/状态)
    silentCalibrate();
    // 轮询微信检测 + 自动校准 + 统计刷新
    setInterval(async () => {
      await refreshWechat();
      await refreshStats();
      const changed = await invoke("check_rect_changed");
      if (changed) {
        // 窗口变化自动静默重校准 (不打扰用户)
        await silentCalibrate();
      }
    }, 5000);
    // 注册全局快捷键
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });
</script>

<main>
  <!-- 批 A v4: 未登录时显示登录/注册面板 -->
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
          <!-- v5.3.1 老板 8/26 拍板: 记住账号密码 30天 -->
          <label class="auth-remember">
            <input type="checkbox" bind:checked={rememberLogin} />
            <span>记住账号和密码 30 天</span>
          </label>
          {#if rememberDaysLeft > 0}
            <div class="auth-note subtle">当前已记住, 还剩 {rememberDaysLeft} 天</div>
          {/if}
          {#if authErr}<div class="auth-err">{authErr}</div>{/if}
          {#if authNote}<div class="auth-note">{authNote}</div>{/if}
          <button class="auth-btn primary" disabled={authBusy} onclick={doLogin}>
            {authBusy ? "登录中..." : "登 录"}
          </button>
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
          <!-- v5.3.1 老板 8/26 拍板: 记住账号密码 30天 -->
          <label class="auth-remember">
            <input type="checkbox" bind:checked={rememberLogin} />
            <span>注册后记住账号和密码 30 天</span>
          </label>
          {#if authErr}<div class="auth-err">{authErr}</div>{/if}
          {#if authNote}<div class="auth-note">{authNote}</div>{/if}
          <button class="auth-btn primary" disabled={authBusy} onclick={doRegister}>
            {authBusy ? "注册中..." : "注 册"}
          </button>
          <div class="auth-switch">
            已有账号? <a onclick={() => { authView = "login"; authErr = ""; authNote = ""; }}>直接登录</a>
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
    <div class="qr-overlay" onclick={() => showQrDialog = false}>
      <div class="qr-card" onclick={(e) => e.stopPropagation()}>
        <h2>扫码支付</h2>
        <p class="qr-plan">套餐: {plans.find(p => p.id === selectedPlan)?.name}</p>
        <p class="qr-price">金额: ¥{plans.find(p => p.id === selectedPlan)?.price}</p>
        {#if orderResult.url_qrcode}
          <img class="qr-img" src={orderResult.url_qrcode} alt="支付二维码" />
        {/if}
        <p class="qr-tip">请用微信扫描二维码完成支付, 支付成功后套餐自动激活</p>
        <p class="qr-tip subtle">订单号: {orderResult.trade_no}</p>
        <button class="auth-btn" onclick={() => showQrDialog = false}>关闭</button>
      </div>
    </div>
  {/if}

  <!-- 顶栏: V LOGO + 名称 + 运行状态 -->
  <header class="topbar">
    <div class="brand">
      <Icon name="logo" size={22} />
      <span class="brand-name">微客AI助手</span>
    </div>
    <div class="top-status">
      <span class="dot" class:ok={running} class:off={!running}></span>
      <span>{running ? "运行中" : "已停止"}</span>
    </div>
    <!-- 批 A v4: 套餐状态徽章 -->
    {#if authed && account}
      <div class="account-badge" class:active={account.active}>
        {#if account.active}
          <span class="badge-icon">●</span>
          {account.plan === "yearly" ? "年卡" : account.plan === "quarterly" ? "季卡" : "月卡"}
          · 剩余 {account.days_left ?? "?"} 天
        {:else}
          <span class="badge-icon">!</span>
          未激活
        {/if}
        <button class="badge-action" onclick={() => { selectedPlan = "monthly"; page = "plans"; }}>续费/购买</button>
        <button class="badge-logout" onclick={doLogout} title="退出登录">×</button>
      </div>
    {/if}
  </header>

  {#if page === "home"}
    <!-- 工作台: 状态 + 主操作 -->
    <section class="home">
      <!-- 当前状态 (大字) -->
      <div class="status-banner" class:kind={statusKind}>
        <span class="status-dot" class:kind={statusKind}></span>
        <span class="status-text">{statusText}</span>
      </div>

      <!-- v5.3 CURRENT FLOW 时间线 (老板 8/25 17:45+ 拍板) -->
      {#if flow.length > 0}
        <div class="flow">
          <div class="section-title">实时事件流</div>
          {#each flow as ev (ev.time + ev.text)}
            <div class="flow-item">
              <span class="flow-time">{ev.time}</span>
              <span class="flow-dot" class:kind={ev.kind}></span>
              <span class="flow-text">{ev.text}</span>
            </div>
          {/each}
        </div>
      {/if}

      <!-- v5.3 大红色 CTA + 主操作按钮 -->
      <div class="actions">
        {#if running}
          <button class="btn btn-cta-danger" onclick={stopAudio}>停止运行</button>
        {:else}
          <button class="btn btn-cta-primary" onclick={startAudio}>开始运行</button>
        {/if}
        <button class="btn btn-secondary" onclick={runNow} title="Ctrl+Enter">立即回复</button>
        <!-- 老板 8/25 17:45+ 拍板: 屏幕校准按钮完全移除 (后台自动静默校准) -->
      </div>

      <!-- v5.3 统计驾驶舱 4 宫格 (老板 17:45+ 拍板) -->
      <div class="dashboard">
        <div class="stat-card">
          <div class="stat-num">{stats.today.fires || 0}</div>
          <div class="stat-label">今日触发</div>
        </div>
        <div class="stat-card">
          <div class="stat-num">{stats.today.replies || 0}</div>
          <div class="stat-label">今日回复</div>
        </div>
        <div class="stat-card">
          <div class="stat-num">{(stats.today.hit_rate || 0).toFixed(0)}%</div>
          <div class="stat-label">命中率</div>
        </div>
        <div class="stat-card">
          <div class="stat-num">{((stats.today.avg_latency_ms || 0) / 1000).toFixed(1)}s</div>
          <div class="stat-label">平均延迟</div>
        </div>
      </div>

      <!-- v5.3 跳过统计 (细分) -->
      {#if (stats.today.blacklist_skips || 0) + (stats.today.group_skips || 0) + (stats.today.dead_loops || 0) + (stats.today.dedup_skips || 0) + (stats.today.kb_hits || 0) > 0}
        <div class="skip-stats">
          跳过: 黑名单 {stats.today.blacklist_skips || 0} · 群聊未@ {stats.today.group_skips || 0} · 死循环 {stats.today.dead_loops || 0} · 防抖 {stats.today.dedup_skips || 0} · KB命中 {stats.today.kb_hits || 0}
        </div>
      {/if}

      <!-- 运行信息 (轻量) -->
      <div class="info-grid">
        <div class="info-item">
          <span class="dot" class:ok={wechatOk} class:off={!wechatOk}></span>
          <span>微信 {wechatOk ? `已检测 (${wechatPids.length} 个)` : "未检测到"}</span>
        </div>
        <div class="info-item">
          <span class="dot ok"></span>
          <span>名单 {whitelist.length} 人</span>
        </div>
        <div class="info-item">
          <span class="dot" class:off={blacklist.length === 0}></span>
          <span>黑名单 {blacklist.length} 人</span>
        </div>
        <div class="info-item">
          <span class="dot ok"></span>
          <span>{lastCalibAt ? `校准 ${Math.round((Date.now() - lastCalibAt) / 1000)}s 前` : '校准中...'}</span>
        </div>
      </div>

      <!-- 最近回复 -->
      <div class="recent">
        <div class="section-title">最近回复</div>
        {#if recent.length === 0}
          <div class="empty">暂无记录，收到消息后自动回复会显示在这里</div>
        {:else}
          {#each recent as r}
            <div class="recent-item">
              <span class="recent-time">{r.time}</span>
              <span class="recent-chat">{r.chat}</span>
              <span class="recent-text">{r.text}</span>
            </div>
          {/each}
        {/if}
      </div>
    </section>

  {:else if page === "persona"}
    <section>
      <div class="section-title">人设</div>
      <p class="hint">选择 AI 的说话风格</p>
      <div class="card-grid">
        {#each personas as p}
          <button class="card card-select {p.id === activePersona?.id ? 'active' : ''}" onclick={() => setPersona(p.id)}>
            <div class="card-icon"><Icon name="persona" size={20} /></div>
            <div class="card-title">{p.name}</div>
            <div class="card-desc">{p.scene}</div>
          </button>
        {/each}
      </div>
    </section>

  {:else if page === "kb"}
    <section>
      <div class="section-title">资料</div>
      <div class="row">
        <button class="btn btn-secondary" onclick={loadKb}>刷新</button>
      </div>
      <div class="sub-title">已学习 ({kbGeneral.length + kbAuto.length})</div>
      {#each [...kbGeneral, ...kbAuto] as e}
        <div class="kb-item">
          <div class="kb-q">{e.q}</div>
          <div class="kb-a">{e.a}</div>
          <div class="kb-tag">{e.source === "manual" ? "手动" : "自动学习"}</div>
        </div>
      {/each}
      {#if kbGeneral.length + kbAuto.length === 0}
        <div class="empty">暂无资料，可在素材库上传图片/文件自动学习</div>
      {/if}
    </section>

  {:else if page === "media"}
    <section>
      <div class="section-title">素材</div>
      <p class="hint">上传图片/文件，AI 自动学习并可按需发送</p>
      <div class="row">
        <button class="btn btn-primary" onclick={uploadMedia} disabled={uploadBusy}>
          {uploadBusy ? "学习中..." : "上传素材"}
        </button>
      </div>
      {#if uploadNote}<div class="note">{uploadNote}</div>{/if}
      <div class="card-grid">
        {#each mediaItems as m}
          <div class="card">
            <div class="card-icon"><Icon name="folder" size={20} /></div>
            <div class="card-title">{m.filename}</div>
            <div class="card-desc">{m.kb_q || "学习中..."}</div>
            <button class="btn btn-danger btn-sm" onclick={() => deleteMedia(m.source_ref)}>删除</button>
          </div>
        {/each}
      </div>
      {#if mediaItems.length === 0}
        <div class="empty">暂无素材</div>
      {/if}
    </section>

  {:else if page === "whitelist"}
    <section>
      <div class="section-title">自动回复名单</div>
      <p class="hint">只有名单内的联系人才会收到自动回复</p>
      <div class="row">
        <input bind:value={whitelistInput} placeholder="输入联系人名称" />
        <button class="btn btn-primary" onclick={addWhitelist}>添加</button>
      </div>
      <div class="list">
        {#each whitelist as w}
          <div class="list-item">
            <span>{w}</span>
            <button class="btn btn-danger btn-sm" onclick={() => removeWhitelist(w)}>删除</button>
          </div>
        {/each}
      </div>
      <div class="row">
        <button class="btn btn-secondary" onclick={saveWhitelist}>保存</button>
      </div>
    </section>

  {:else if page === "blacklist"}
    <section>
      <div class="section-title">黑名单</div>
      <p class="hint">命中黑名单直接跳过，不走 AI 回复（v5.3 老板 17:45+ 拍板）</p>
      <div class="row">
        <input bind:value={blacklistInput} placeholder="输入联系人名称" />
        <button class="btn btn-primary" onclick={addBlacklist}>添加</button>
      </div>
      <div class="list">
        {#each blacklist as b}
          <div class="list-item">
            <span>{b}</span>
            <button class="btn btn-danger btn-sm" onclick={() => removeBlacklist(b)}>删除</button>
          </div>
        {/each}
      </div>
      <div class="row">
        <button class="btn btn-secondary" onclick={saveBlacklist}>保存</button>
      </div>
    </section>

  {:else if page === "plans"}
    <section>
      <div class="section-title">购买套餐</div>
      <p class="hint">选择套餐并使用微信扫码支付，支付成功后自动激活</p>

      {#if plans.length === 0}
        <div class="empty">套餐加载中...</div>
      {:else}
        <div class="plans-grid">
          {#each plans as p}
            <div class="plan-card" class:selected={selectedPlan === p.id} onclick={() => selectedPlan = p.id}>
              <div class="plan-name">{p.name}</div>
              <div class="plan-price">¥{p.price}</div>
              <div class="plan-days">{p.days} 天</div>
              <div class="plan-label">{p.label}</div>
            </div>
          {/each}
        </div>
        {#if authErr}<div class="auth-err">{authErr}</div>{/if}
        <button class="auth-btn primary buy-btn" disabled={payBusy} onclick={() => buyPlan(selectedPlan)}>
          {payBusy ? "创建订单中..." : `立即购买 ${plans.find(p => p.id === selectedPlan)?.name}`}
        </button>
        <p class="plans-tip">支付完成后套餐自动激活，无须刷新页面</p>
      {/if}
    </section>

  {:else if page === "settings"}
    <section>
      <div class="section-title">设置</div>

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

      <!-- v5.3 (老板 17:45+ 拍板): 我的昵称 (群聊 @检测) -->
      <div class="card">
        <div class="setting-row">
          <span>我的昵称</span>
          <span class="hint">群聊中只有 @我才回复 (留空跳过群聊)</span>
        </div>
        <div class="row">
          <input bind:value={myNickname} placeholder="如:老板 / 李总 / Boss" />
          <button class="btn btn-primary" onclick={saveNickname}>保存</button>
        </div>
      </div>

      <div class="card">
        <div class="setting-row">
          <span>自动发送</span>
          <span class="hint">开启后 AI 回复自动发送，关闭后需要手动确认</span>
          <button class="toggle {autoSend ? 'on' : ''}" onclick={() => autoSend = !autoSend}>
            {autoSend ? "开" : "关"}
          </button>
        </div>
      </div>

      <!-- v5.3 快捷键说明 -->
      <div class="card">
        <div class="setting-row">
          <span>快捷键</span>
          <span class="hint">
            <kbd>Ctrl</kbd> + <kbd>Enter</kbd> 立即回复
          </span>
        </div>
      </div>
      <div class="card">
        <div class="setting-row">
          <span>服务连接</span>
          <button class="btn btn-secondary" onclick={testConnect}>测试连接</button>
        </div>
      </div>
      {#if settingNote}<div class="note">{settingNote}</div>{/if}
      <div class="card">
        <div class="setting-row">
          <span>关于</span>
          <span class="hint">微客AI助手 v0.1.0</span>
        </div>
      </div>
    </section>
  {/if}

  <!-- 底部功能入口 (7 个, v5.3 加黑名单) -->
  <nav class="bottom-nav">
    <button class:active={page === "home"} onclick={() => page = "home"}><Icon name="home" size={18} />工作台</button>
    <button class:active={page === "persona"} onclick={() => page = "persona"}><Icon name="persona" size={18} />人设</button>
    <button class:active={page === "kb"} onclick={() => page = "kb"}><Icon name="book" size={18} />资料</button>
    <button class:active={page === "media"} onclick={() => page = "media"}><Icon name="folder" size={18} />素材</button>
    <button class:active={page === "whitelist"} onclick={() => page = "whitelist"}><Icon name="shield" size={18} />白名单</button>
    <button class:active={page === "blacklist"} onclick={() => page = "blacklist"}><Icon name="shield" size={18} />黑名单</button>
    {#if !account?.active}
      <button class:active={page === "plans"} onclick={() => page = "plans"} class="highlight"><Icon name="cart" size={18} />购买套餐</button>
    {/if}
    <button class:active={page === "settings"} onclick={() => page = "settings"}><Icon name="gear" size={18} />设置</button>
  </nav>

  <!-- X 关闭确认弹窗 (老板 8/25 12:33+ 拍板: 最小化/退出 + 记住选择) -->
  {#if closeDialog}
    <div class="close-overlay">
      <div class="close-dialog">
        <div class="close-title">关闭微客AI助手</div>
        <div class="close-text">选择最小化后，程序将继续在后台监听消息；选择退出将完全关闭程序。</div>
        <label class="close-remember">
          <input type="checkbox" bind:checked={closeRemember} />
          记住我的选择（下次不再询问）
        </label>
        <div class="close-actions">
          <button class="btn btn-secondary close-btn" onclick={() => chooseClose("minimize")}>最小化</button>
          <button class="btn btn-danger close-btn" onclick={() => chooseClose("exit")}>退出</button>
        </div>
      </div>
    </div>
  {/if}
</main>

<style>
/* 批 A v4: 登录/注册/购买 (老板 8/25 拍板, 走云端账号) */
.auth-overlay {
  position: fixed; inset: 0; z-index: 9999;
  background: linear-gradient(135deg, #06b6d4 0%, #0891b2 100%);
  display: flex; align-items: center; justify-content: center;
  padding: 20px;
}
.auth-card {
  background: var(--bg-card, #fff);
  border-radius: 16px;
  padding: 32px 28px;
  width: 100%; max-width: 380px;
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
.auth-field input:focus { border-color: #06b6d4; }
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
.sms-btn:disabled { color: var(--text-tertiary, #999); cursor: not-allowed; }
.auth-err {
  font-size: 13px; color: #dc2626; margin: 8px 0;
}
.auth-note {
  font-size: 13px; color: #059669; margin: 8px 0;
}
.auth-note.subtle {
  color: #6b7280;
  font-size: 12px;
}
.auth-remember {
  display: flex; align-items: center; gap: 8px;
  font-size: 13px; color: #4b5563;
  margin: 8px 0; cursor: pointer; user-select: none;
}
.auth-remember input[type="checkbox"] {
  width: 16px; height: 16px; cursor: pointer;
  accent-color: var(--brand-500, #06b6d4);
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
  background: #06b6d4; color: #fff;
  margin-top: 8px;
}
.auth-switch {
  text-align: center; font-size: 13px; color: var(--text-secondary, #666);
  margin-top: 14px;
}
.auth-switch a {
  color: #06b6d4; cursor: pointer; text-decoration: none;
}
.auth-footer {
  text-align: center; font-size: 11px; color: var(--text-tertiary, #999);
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
.account-badge.active { border-color: #10b981; color: #059669; }
.account-badge .badge-icon { font-size: 10px; }
.account-badge .badge-action {
  padding: 2px 8px; font-size: 11px;
  background: #06b6d4; color: #fff; border: none;
  border-radius: 6px; cursor: pointer;
}
.account-badge .badge-logout {
  width: 22px; height: 22px; padding: 0; font-size: 16px;
  background: transparent; color: var(--text-secondary, #666);
  border: none; cursor: pointer; line-height: 1;
}
.account-badge .badge-logout:hover { color: #dc2626; }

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
.plan-card:hover { border-color: #06b6d4; transform: translateY(-2px); }
.plan-card.selected {
  border-color: #06b6d4;
  background: rgba(6, 182, 212, 0.05);
}
.plan-name { font-size: 14px; color: var(--text-secondary, #666); }
.plan-price { font-size: 24px; font-weight: 600; color: #06b6d4; margin: 6px 0; }
.plan-days { font-size: 12px; color: var(--text-tertiary, #999); }
.plan-label { font-size: 11px; color: var(--text-secondary, #666); margin-top: 4px; }
.buy-btn { margin-top: 16px; }
.plans-tip {
  text-align: center; font-size: 12px; color: var(--text-tertiary, #999);
  margin-top: 12px;
}
.empty { padding: 32px; text-align: center; color: var(--text-secondary, #666); }
.highlight { color: #06b6d4; }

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
.qr-img {
  width: 220px; height: 220px; margin: 16px auto;
  display: block; border: 1px solid var(--border-color, #e5e7eb);
}
.qr-tip { font-size: 13px; color: var(--text-secondary, #666); margin: 8px 0; }
.qr-tip.subtle { font-size: 11px; color: var(--text-tertiary, #999); }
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
    padding: 10px 20px; background: var(--card); border-bottom: 1px solid var(--border);
  }
  .brand { display: flex; align-items: center; gap: 8px; }
  .brand-name { font-size: 15px; font-weight: 600; }
  .top-status { display: flex; align-items: center; gap: 6px; font-size: 13px; color: var(--text-2); }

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

  /* 状态横幅 */
  .status-banner {
    display: flex; align-items: center; gap: 10px;
    padding: 14px 16px; background: var(--card); border-radius: var(--radius);
    box-shadow: var(--shadow); margin-bottom: 16px;
  }
  .status-dot { width: 10px; height: 10px; border-radius: 50%; flex-shrink: 0; }
  .status-dot.kind-working { background: var(--brand); animation: pulse 1s infinite; }
  .status-dot.kind-success { background: var(--status-ok); }
  .status-dot.kind-warn { background: var(--status-warn); }
  .status-dot.kind-error { background: var(--status-err); }
  .status-dot.kind-idle { background: var(--status-idle); }
  .status-text { font-size: 15px; font-weight: 500; }

  /* 主操作 */
  .actions { display: flex; gap: 10px; margin-bottom: 16px; flex-wrap: wrap; }
  .home { display: flex; flex-direction: column; }

  /* 按钮 */
  .btn {
    display: inline-flex; align-items: center; gap: 6px; justify-content: center;
    padding: 9px 18px; border-radius: var(--radius); border: none;
    font-size: 14px; font-weight: 500; cursor: pointer; font-family: var(--font);
    transition: background .15s;
  }
  .btn:active { transform: scale(.97); }
  .btn:disabled { opacity: .5; cursor: not-allowed; }
  .btn-primary { background: var(--wx-green); color: #fff; }
  .btn-primary:hover:not(:disabled) { background: var(--wx-green-hover); }
  .btn-secondary { background: var(--card); color: var(--text); border: 1px solid var(--border); }
  .btn-secondary:hover { background: var(--bg); }
  .btn-danger { background: var(--wx-red); color: #fff; }
  .btn-danger:hover { background: #e04545; }
  .btn-sm { padding: 4px 10px; font-size: 12px; }

  /* v5.3 (老板 8/25 17:45+ 拍板): 大红色 CTA + 大尺寸主操作 */
  .btn-cta-primary, .btn-cta-danger {
    flex: 1; min-height: 52px; font-size: 16px; font-weight: 600;
    border-radius: var(--radius); border: none; cursor: pointer;
    display: inline-flex; align-items: center; justify-content: center; gap: 6px;
    transition: all .15s; box-shadow: 0 2px 8px rgba(220,38,38,.25);
  }
  .btn-cta-primary {
    background: linear-gradient(135deg, #FA5151 0%, #E04545 100%);
    color: #fff;
  }
  .btn-cta-primary:hover:not(:disabled) { background: linear-gradient(135deg, #E04545 0%, #C03838 100%); }
  .btn-cta-danger {
    background: linear-gradient(135deg, #999 0%, #777 100%);
    color: #fff;
  }
  .btn-cta-danger:hover:not(:disabled) { background: linear-gradient(135deg, #777 0%, #555 100%); }
  .btn-cta-primary:active, .btn-cta-danger:active { transform: scale(.97); }

  /* v5.3 CURRENT FLOW 时间线 */
  .flow {
    background: var(--card); border-radius: var(--radius); padding: 10px 14px; margin-bottom: 14px;
    max-height: 180px; overflow-y: auto;
  }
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
  .flow-text { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  /* v5.3 统计驾驶舱 4 宫格 */
  .dashboard {
    display: grid; grid-template-columns: 1fr 1fr 1fr 1fr; gap: 8px; margin-bottom: 12px;
  }
  .stat-card {
    background: var(--card); border-radius: var(--radius);
    padding: 14px 8px; text-align: center;
    border: 1px solid var(--border);
    transition: transform .15s;
  }
  .stat-card:hover { transform: translateY(-2px); box-shadow: 0 2px 8px rgba(26,26,26,.08); }
  .stat-num { font-size: 22px; font-weight: 700; color: var(--brand); line-height: 1.1; }
  .stat-card:nth-child(2) .stat-num { color: var(--wx-green); }
  .stat-card:nth-child(4) .stat-num { color: var(--wx-red); }
  .stat-label { font-size: 11px; color: var(--text-3); margin-top: 4px; }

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
  .info-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin-bottom: 16px; }
  .info-item {
    display: flex; align-items: center; gap: 8px; padding: 10px 12px;
    background: var(--card); border-radius: var(--radius-sm); font-size: 13px; color: var(--text-2);
  }

  /* 最近回复 */
  .recent { background: var(--card); border-radius: var(--radius); padding: 14px 16px; }
  .section-title { font-size: 14px; font-weight: 600; margin-bottom: 10px; }
  .sub-title { font-size: 13px; color: var(--text-2); margin: 10px 0 6px; }
  .hint { font-size: 12px; color: var(--text-3); margin: 0 0 12px; }
  .empty { color: var(--text-3); font-size: 13px; padding: 20px 0; text-align: center; }
  .note { font-size: 13px; color: var(--wx-green); margin: 8px 0; }
  .recent-item { display: flex; gap: 10px; padding: 8px 0; border-bottom: 1px solid var(--border); font-size: 13px; }
  .recent-item:last-child { border-bottom: none; }
  .recent-time { color: var(--text-3); font-size: 12px; flex-shrink: 0; }
  .recent-chat { font-weight: 500; color: var(--brand); flex-shrink: 0; }
  .recent-text { color: var(--text-2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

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
  .kb-q { font-weight: 500; font-size: 13px; }
  .kb-a { font-size: 13px; color: var(--text-2); margin-top: 2px; }
  .kb-tag { position: absolute; top: 8px; right: 10px; font-size: 11px; color: var(--text-3); }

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

  /* 设置 */
  .setting-row { display: flex; align-items: center; gap: 12px; justify-content: space-between; padding: 8px 0; }
  .setting-row span:first-child { font-weight: 500; }
  .toggle {
    padding: 4px 14px; border-radius: 20px; border: none; cursor: pointer; font-size: 12px;
    background: var(--status-idle); color: #fff;
  }
  .toggle.on { background: var(--wx-green); }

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
    display: flex; align-items: center; justify-content: center; z-index: 1000;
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
</style>
