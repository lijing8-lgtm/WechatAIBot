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
  let running = $state(false);          // 消息识别是否运行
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
  let page = $state("home");            // home / rules / persona / kb / media / whitelist / blacklist / plans / settings / account
  // 老板 8/27 02:30+ 拍板: 帮助弹窗开关
  let showHelp = $state(false);
  let personas = $state([]);
  let activePersona = $state(null);
  let kbGeneral = $state([]);
  let kbAuto = $state([]);
  // 资料页手动 KB 输入 (老板 8/27 17:14+ 拍板)
  let kbQInput = $state("");
  let kbAInput = $state("");
  let kbNote = $state("");
  let mediaItems = $state([]);
  let whitelist = $state([]);
  let whitelistInput = $state("");
  // v5.3 黑名单 (老板 17:45+ 拍板)
  let blacklist = $state([]);
  let blacklistInput = $state("");

  // v5.3.3 规则系统 (老板 17:41 拍板: 关键词/严格白名单/时段 三块, 持久化到 localStorage)
  let rules = $state(loadRules());
  let newKw = $state("");
  let newReply = $state("");
  function loadRules() {
    try {
      const saved = JSON.parse(localStorage.getItem("wechat_ai_rules") || "null");
      if (saved) return saved;
    } catch (_) {}
    return {
      keyword: { enabled: false, entries: [] },         // [{kw, reply}]
      strictWhitelist: false,                            // 严格白名单模式
      timeWindow: { enabled: false, start: "09:00", end: "22:00" },  // 工作时段
    };
  }
  function saveRules() {
    try { localStorage.setItem("wechat_ai_rules", JSON.stringify(rules)); } catch (_) {}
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

    // 后端自动启动消息识别成功 → 同步 running 状态 (老板 8/25 13:28+ 拍 A)
    await listen("trigger-auto-started", () => {
      running = true;
      statusKind = "idle";
      statusText = "正在等待消息...";
      // v5.3 FLOW 加一条
      flow = [
        { time: new Date().toLocaleTimeString("zh-CN", { hour12: false }),
          kind: "success", text: "消息识别已启动" },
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
  let authPwdInput2 = $state("");           // 老板 8/27 P3 拍板: 确认密码 (重置密码视图)
  let authSmsCode = $state("");
  let authBusy = $state(false);
  let authErr = $state("");
  let authNote = $state("");
  let smsCooldown = $state(0);             // 倒计时秒
  let rememberLogin = $state(true);        // 老板 8/26 拍板: 记住账号密码 30天 (默认勾选)
  let rememberDaysLeft = $state(0);        // 距到期天数 (仅显示用)
  let licenseActive = $state(false);        // 老板 8/26 12:59 拍板: 套餐激活状态 (false=AI走兜底)

  // 套餐
  let plans = $state([]);
  let selectedPlan = $state("monthly");
  let orderResult = $state(null);           // {trade_no, url_qrcode, url}
  let showQrDialog = $state(false);
  let payBusy = $state(false);
  // 老板 8/26 20:19+ 拍板: 让老板看见订单真实 status, webhook 失效时也能自救
  let payOrderStatus = $state("UNKNOWN");   // UNKNOWN/PENDING/PAID/ACTIVATED
  let payLastCheck = $state(0);             // 上次成功 query 时间戳
  let payForcing = $state(false);           // "我已付款" 按钮触发中

  async function refreshAccount() {
    try {
      const r = await invoke("auth_account");
      // r 是 wechatbot-auth /api/auth/verify 返回 {code, message, data:{user_id, account}}
      const acct = r?.data?.account ?? r?.account ?? r;
      account = acct;
      // 老板 8/26 12:59 拍板: 登录成功即进 UI, 不看 active
      // active 只影响 AI 回复 (未激活走兜底), 不拦截登录
      authed = true;
      authPhone = authPhoneInput;
      licenseActive = !!acct?.active;
    } catch (e) {
      // 没登录 = 未鉴权
      authed = false;
    }
  }

  // 老板 8/26 12:59 拍板: 套餐激活状态 (未激活 → AI 走兜底, UI 显示横幅)
  async function refreshLicense() {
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
      authErr = "重置失败: " + e;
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

  // 老板 8/26 20:19+ 拍板: webhook 失效时让老板主动 reconcile
  async function forceCheckPaid() {
    if (!orderResult?.trade_no) return;
    payForcing = true;
    try {
      // 1) 直接拉取 orders
      try {
        const ro = await invoke("pay_get_orders");
        const orders = ro?.data?.orders ?? ro?.orders ?? [];
        const my = orders.find((o) => o.HupijiaoTradeNo === orderResult.trade_no);
        if (my) payOrderStatus = my.Status || "UNKNOWN";
      } catch (_) {}
      // 2) 主动刷新 license 缓存
      try { await invoke("license_refresh"); } catch (_) {}
      // 3) 重新查询 account
      await refreshAccount();
      if (account?.active) {
        payOrderStatus = "ACTIVATED";
        showQrDialog = false;
        authNote = "支付成功! 套餐已激活";
      } else {
        authNote = `订单 ${payOrderStatus}, 但云端尚未确认激活. 如微信账单已扣款请联系客服手动 reconcile.`;
      }
    } finally {
      payForcing = false;
    }
  }

  async function buyPlan(planId) {
    payBusy = true; authErr = "";
    try {
      const r = await invoke("pay_create_order", { plan: planId });
      orderResult = r?.data ?? r;
      showQrDialog = true;
      payOrderStatus = "PENDING";  // 初始显示, 等待轮询更新
      payLastCheck = Date.now();
      // 启动轮询: 每 5 秒检查订单状态 (双路: verify + orders + license)
      // 老板 8/26 20:19+ 拍板: 不依赖单一信号, 三路任一显示激活即跳转
      const tradeNo = orderResult.trade_no;
      const pollTimer = setInterval(async () => {
        try {
          // 1) 查 verify (auth.active 信号)
          await refreshAccount();
          if (account?.active) {
            payOrderStatus = "ACTIVATED";
            clearInterval(pollTimer);
            showQrDialog = false;
            authNote = "支付成功! 套餐已激活";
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
                    clearInterval(pollTimer);
                    showQrDialog = false;
                    authNote = "支付成功 (订单已确认)! 套餐已激活";
                    return;
                  }
                } catch (_) {}
              }
            }
          } catch (_) {}
          // 3) 查 license (双保险)
          try {
            const rl = await invoke("pay_get_license");
            const lic = rl?.data?.license ?? rl?.license;
            if (lic) {
              try {
                await invoke("license_refresh");
                await refreshAccount();
                if (account?.active) {
                  payOrderStatus = "ACTIVATED";
                  clearInterval(pollTimer);
                  showQrDialog = false;
                  authNote = "支付成功! 套餐已激活";
                  return;
                }
              } catch (_) {}
            }
          } catch (_) {}
          payLastCheck = Date.now();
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
      await invoke("trigger_start_pids", { pids: wechatPids });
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
      await invoke("trigger_stop");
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

  // 资料页手动 KB (老板 8/27 17:14+ 拍板: 资料 = 知识库, 保存结构化文字 KB)
  async function addManualKb() {
    if (!kbQInput.trim() || !kbAInput.trim()) { kbNote = "问题和答案都不能为空"; return; }
    try {
      await invoke("kb_manual_add", { q: kbQInput.trim(), a: kbAInput.trim() });
      kbQInput = ""; kbAInput = ""; kbNote = "已保存到资料库";
      await refreshKb();
    } catch (e) { kbNote = "保存失败: " + e; }
  }

  async function removeManualKb(q) {
    try {
      await invoke("kb_manual_remove", { q });
      await refreshKb();
    } catch (e) { console.error(e); }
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
    // 老板 8/26 12:59 拍板: 启动查一次套餐激活状态
    refreshLicense();
    // 轮询微信检测 + 统计刷新 + 套餐状态 (60s 一次, 后端有缓存)
    setInterval(async () => {
      await refreshWechat();
      await refreshStats();
      if (authed) refreshLicense();
    }, 5000);
    // 老板 8/26 14:48 拍板: 30 秒轮询自动校准 (替换原 5 秒 check_rect_changed→silentCalibrate)
    // 注意: calibrate_now 已对齐 .NET 不再激活微信窗口, 30s 校准仅静默刷新 rect, 不会强制置顶
    setInterval(async () => {
      try {
        const changed = await invoke("check_rect_changed");
        if (changed) {
          await silentCalibrate();
        }
      } catch (e) {
        console.error("[calibrate poll] FAIL:", e);
      }
    }, 30000);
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
          <!-- 老板 8/26 16:46+ 拍板: 记住账号密码 (去"30天") -->
          <label class="auth-remember">
            <input type="checkbox" bind:checked={rememberLogin} />
            <span>注册后记住账号和密码</span>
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
        <p class="qr-tip status-line" class:paid={payOrderStatus === "PAID"} class:active={payOrderStatus === "ACTIVATED"}>
          订单状态: {payOrderStatus} (5秒自动刷新)
        </p>
        {#if payForcing}
          <p class="qr-tip subtle">正在强制刷新激活状态...</p>
        {/if}
        <button class="auth-btn secondary" disabled={payForcing} onclick={forceCheckPaid}>
          我已付款, 强制刷新激活
        </button>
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
    <!-- 老板 8/27 17:14+ 拍板: 套餐徽章改为"账号"按钮, 详情进账号页看 -->
    {#if authed}
      <div class="account-badge">
        <button class="badge-account-btn" onclick={() => { page = "account"; }}>账号</button>
        <button class="badge-logout" onclick={doLogout} title="退出登录">×</button>
      </div>
    {/if}
  </header>

  <!-- 老板 8/26 12:59 拍板: 未激活横幅 (所有回复均为兜底, 非 AI) -->
  {#if authed && !licenseActive}
    <div class="license-banner">
      <span class="license-banner-icon">!</span>
      <span class="license-banner-text">
        <strong>未激活状态</strong>：当前所有自动回复均为<strong>兜底回复</strong>（非 AI 回复），请您尽快激活套餐以启用真正的 AI 智能回复。
      </span>
      <button class="license-banner-btn" onclick={() => { page = "plans"; }}>立即激活</button>
    </div>
  {/if}

  {#if page === "home"}
    <!-- v5.3.3 老板 16:46+ 拍板 A: 实时事件流为主区 (对标 .NET 8/23 WinForms 主列表) -->
    <section class="home">
      <!-- 顶部状态 (大字) -->
      <div class="status-banner" class:kind={statusKind}>
        <span class="status-dot" class:kind={statusKind}></span>
        <span class="status-text">{statusText}</span>
      </div>

      <!-- 主操作 (开始/停止/立即回复) -->
      <div class="actions">
        {#if running}
          <button class="btn btn-cta-danger" onclick={stopAudio}>停止运行</button>
        {:else}
          <button class="btn btn-cta-primary" onclick={startAudio}>开始运行</button>
        {/if}
        <button class="btn btn-secondary" onclick={runNow} title="Ctrl+Enter">立即回复</button>
      </div>

      <!-- 实时事件流 (主区, 占视觉中心) -->
      <div class="flow flow-main">
        <div class="section-title">实时事件流</div>
        {#if flow.length === 0}
          <div class="empty">等待消息... 收到消息后自动回复会实时显示在这里</div>
        {:else}
          {#each flow as ev (ev.time + ev.text)}
            <div class="flow-item">
              <span class="flow-time">{ev.time}</span>
              <span class="flow-dot" class:kind={ev.kind}></span>
              <span class="flow-text">{ev.text}</span>
            </div>
          {/each}
        {/if}
      </div>

      <!-- 跳过细分 (有数据时才显示) -->
      {#if (stats.today.blacklist_skips || 0) + (stats.today.group_skips || 0) + (stats.today.dead_loops || 0) + (stats.today.dedup_skips || 0) > 0}
        <div class="skip-stats">
          跳过: 黑名单 {stats.today.blacklist_skips || 0} · 群聊未@ {stats.today.group_skips || 0} · 死循环 {stats.today.dead_loops || 0} · 防抖 {stats.today.dedup_skips || 0}
        </div>
      {/if}

      <!-- 底部状态条 (对标 .NET 8/23 WinForms 状态栏) -->
      <div class="status-bar">
        <span class="status-bar-item"><span class="dot" class:ok={wechatOk} class:off={!wechatOk}></span>微信{wechatOk ? '在线' : '离线'}</span>
        <span class="status-bar-sep">|</span>
        <span class="status-bar-item">名单 {whitelist.length}</span>
        <span class="status-bar-sep">|</span>
        <span class="status-bar-item">黑名单 {blacklist.length}</span>
        <span class="status-bar-sep">|</span>
        <span class="status-bar-item">今日触发 {stats.today.fires || 0}</span>
        <span class="status-bar-sep">|</span>
        <span class="status-bar-item">今日回复 {stats.today.replies || 0}</span>
        <span class="status-bar-sep">|</span>
        <span class="status-bar-item">命中 {(stats.today.hit_rate || 0).toFixed(0)}%</span>
      </div>
    </section>

  {:else if page === "rules"}
    <!-- v5.3.3 老板 17:41 拍板: 规则系统 - 关键词/严格白名单/时段 三块 -->
    <section class="rules-section">
      <div class="section-title">规则</div>
      <p class="hint">自定义触发/回复规则，覆盖默认行为</p>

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

      <!-- 规则 2: 严格白名单 -->
      <div class="rule-card">
        <div class="rule-card-head">
          <span class="rule-card-icon"><Icon name="shield" size={18} /></span>
          <span class="rule-card-title">严格白名单模式</span>
          <label class="rule-switch">
            <input type="checkbox" bind:checked={rules.strictWhitelist} onchange={saveRules} />
            <span class="rule-switch-slider"></span>
          </label>
        </div>
        <p class="rule-card-desc">开启后，仅对白名单联系人自动回复；非白名单一律不回复 (默认关闭 = 全部回复)</p>
        {#if rules.strictWhitelist}
          <div class="rule-warn">当前白名单共 {whitelist.length} 人，未在白名单的客户将被跳过</div>
        {/if}
      </div>

      <!-- 规则 3: 时段规则 -->
      <div class="rule-card">
        <div class="rule-card-head">
          <span class="rule-card-icon"><Icon name="folder" size={18} /></span>
          <span class="rule-card-title">工作时段</span>
          <label class="rule-switch">
            <input type="checkbox" bind:checked={rules.timeWindow.enabled} onchange={saveRules} />
            <span class="rule-switch-slider"></span>
          </label>
        </div>
        <p class="rule-card-desc">仅在指定时段自动回复，其他时段静默 (避免深夜打扰)</p>
        {#if rules.timeWindow.enabled}
          <div class="rule-time-row">
            <span class="rule-time-label">开始</span>
            <input class="rule-input rule-input-time" type="time" bind:value={rules.timeWindow.start} onchange={saveRules} />
            <span class="rule-time-label">结束</span>
            <input class="rule-input rule-input-time" type="time" bind:value={rules.timeWindow.end} onchange={saveRules} />
          </div>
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

  {:else if page === "account"}
    <!-- 老板 8/27 17:14+ 拍板: 账号页 (账号/有效期/推荐码/剩余时长/套餐/推荐人数/奖励时长) -->
    <section>
      <div class="section-title">账号</div>
      <div class="account-detail">
        <div class="account-row"><span class="account-label">手机账号</span><span>{authPhone || (account?.phone ?? "—")}</span></div>
        <div class="account-row"><span class="account-label">支付套餐</span><span>{account ? (account.plan === "yearly" ? "年卡" : account.plan === "quarterly" ? "季卡" : account.plan === "monthly" ? "月卡" : "未购买") : "—"}</span></div>
        <div class="account-row"><span class="account-label">套餐状态</span><span class:ok-text={account?.active}>{account?.active ? "已激活" : "未激活"}</span></div>
        <div class="account-row"><span class="account-label">有效期至</span><span>{account?.expires_at ?? "—"}</span></div>
        <div class="account-row"><span class="account-label">剩余时长</span><span>{account?.days_left ?? "—"} 天</span></div>
        <div class="account-row"><span class="account-label">我的推荐码</span><span class="mono">{account?.referral_code ?? "—"}</span></div>
        <div class="account-row"><span class="account-label">已推荐用户</span><span>{account?.referral_count ?? 0} 人</span></div>
        <div class="account-row"><span class="account-label">推荐奖励时长</span><span>{account?.referral_bonus_days ?? 0} 天</span></div>
      </div>
      <div class="row">
        <button class="btn btn-primary" onclick={() => { selectedPlan = "monthly"; page = "plans"; }}>购买 / 续费套餐</button>
        <button class="btn btn-secondary" onclick={refreshLicense}>刷新状态</button>
      </div>
      {#if account?.referral_code}
        <p class="hint">把推荐码分享给朋友, 朋友购买套餐后双方都获得奖励时长</p>
      {/if}
    </section>

  {:else if page === "kb"}
    <section>
      <div class="section-title">资料</div>
      <!-- 老板 8/27 17:14+ 拍板: 资料 = 知识库, 手动添加结构化文字 KB -->
      <div class="kb-add-card">
        <div class="sub-title">添加资料 (问题 + 答案)</div>
        <input bind:value={kbQInput} placeholder="问题, 如: 你们的退货政策是什么" />
        <textarea bind:value={kbAInput} rows="3" placeholder="答案, 如: 支持7天无理由退货, 请在收到商品后联系客服"></textarea>
        <div class="row">
          <button class="btn btn-primary" onclick={addManualKb}>保存</button>
          <button class="btn btn-secondary" onclick={loadKb}>刷新</button>
          {#if kbNote}<span class="hint">{kbNote}</span>{/if}
        </div>
      </div>
      <div class="sub-title">已保存 ({kbGeneral.length + kbAuto.length})</div>
      {#each kbGeneral as e}
        <div class="kb-item">
          <div class="kb-q">{e.q}</div>
          <div class="kb-a">{e.a}</div>
          <div class="kb-tag">手动</div>
          <button class="btn btn-danger btn-sm" onclick={() => removeManualKb(e.q)}>删除</button>
        </div>
      {/each}
      {#each kbAuto as e}
        <div class="kb-item">
          <div class="kb-q">{e.q}</div>
          <div class="kb-a">{e.a}</div>
          <div class="kb-tag">自动学习</div>
        </div>
      {/each}
      {#if kbGeneral.length + kbAuto.length === 0}
        <div class="empty">暂无资料。可在上方手动添加, 或在素材页上传图片/文件自动学习</div>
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
          <span class="hint">微客AI助手 v5.4.0</span>
        </div>
      </div>
      <!-- 老板 8/27 02:30+ 拍板: 帮助按钮 + 弹窗显示帮助内容 (P0 轻量变更) -->
      <div class="card">
        <div class="setting-row">
          <span>帮助</span>
          <span class="hint">查看使用说明、白名单机制、快捷键</span>
          <button class="btn btn-secondary" onclick={() => showHelp = true}>
            <Icon name="help" size={16} />
            <span>查看帮助</span>
          </button>
        </div>
      </div>
    </section>
  {/if}

  <!-- 底部功能入口 (7 个, v5.3 加黑名单) -->
  <nav class="bottom-nav">
    <button class:active={page === "home"} onclick={() => page = "home"}><Icon name="home" size={18} />工作台</button>
    <button class:active={page === "rules"} onclick={() => page = "rules"}><Icon name="book" size={18} />规则</button>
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
          <p>微客AI助手是一款<strong>微信消息自动回复工具</strong>。它会一直帮你在电脑上看管微信消息:</p>
          <ul>
            <li>收到指定联系人的消息后,<strong>自动调用人工智能</strong>思考回复内容,然后<strong>自动发送</strong>给对方</li>
            <li>不在名单里的联系人,会自动跳过,<strong>绝对不会误发</strong></li>
          </ul>
          <p>适合做客服、销售、微商、个人助理等需要自动回复微信消息的场景。</p>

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
            <li>登录之后,<strong>您必须主动点击"开始运行"</strong>按钮,软件才会开始工作</li>
            <li><strong>不点击"开始运行",软件不会读取屏幕,也不会操作鼠标和键盘</strong></li>
            <li>您可以随时点击"停止运行"让软件立即停止工作</li>
          </ul>
          <p>整个过程<strong>完全由您掌控</strong>,没有您的同意,软件什么都不会做。</p>

          <h4 class="help-h3">工作原理</h4>
          <p>本软件是这样工作的:</p>
          <ol>
            <li><strong>读取您电脑屏幕上的内容</strong> —— 通过系统提供的截图功能,获取屏幕上显示的内容</li>
            <li><strong>自动操作鼠标和键盘</strong> —— 用自动化的方式模拟人类点击和输入</li>
            <li><strong>用人工智能分析屏幕内容</strong> —— 识别屏幕上的聊天消息,自动生成回复内容</li>
            <li><strong>自动发送给客户</strong> —— 通过真实的鼠标点击和键盘输入,把回复内容发送到微信里</li>
          </ol>

          <h4 class="help-h3">完全合规,没有任何违规行为</h4>
          <p>请您<strong>放心使用</strong>,本软件<strong>完全合规</strong>:</p>
          <ul>
            <li><strong>不修改任何软件</strong> —— 不修改微信、不修改操作系统、不修改其他任何程序</li>
            <li><strong>不破解任何协议</strong> —— 不破解微信协议、不读取您的微信账号密码</li>
            <li><strong>不注入代码</strong> —— 不向任何程序注入代码、不挂钩任何程序(英文术语叫 hook)</li>
            <li><strong>完全模拟人类行为</strong> —— 软件的所有操作都和真人一样,通过鼠标点击和键盘输入完成</li>
            <li><strong>您随时可以停止</strong> —— 任何时候点"停止运行"软件就立刻停止</li>
          </ul>
          <p>本软件<strong>不涉及任何破解和违规操作</strong>,所有功能都是基于<strong>完全公开的系统接口</strong>实现。</p>

          <hr class="help-hr" />

          <!-- 三、怎么开始使用 -->
          <h3 class="help-h2">三、怎么开始使用(快速上手)</h3>
          <p>按顺序完成下面 5 步就能开始使用:</p>
          <ol>
            <li><strong>下载并安装软件</strong>(找卖家或官网下载)</li>
            <li><strong>注册一个账号</strong>(用手机号 + 验证码注册,设置密码)</li>
            <li><strong>登录账号</strong>(用刚才注册的手机号和密码登录)</li>
            <li><strong>打开微信并登录</strong>(微信要保持登录状态)</li>
            <li><strong>设置自动回复名单</strong>(在"自动回复名单"页面输入你想要自动回复的联系人名字)</li>
            <li><strong>点击"开始运行"</strong>(回到"工作台"页面,点击"开始运行"按钮)</li>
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

          <!-- 五、各页面说明 -->
          <h3 class="help-h2">五、各页面说明</h3>
          <p>软件底部有 9 个标签按钮可以切换页面。下面挨个介绍。</p>

          <h4 class="help-h3">1. 工作台(打开软件默认进入的页面)</h4>
          <p><strong>作用</strong>:控制软件的启动和停止,查看实时运行情况。</p>
          <p><strong>能看到什么</strong>:</p>
          <ul>
            <li><strong>顶部大字</strong>:当前软件状态(比如"等待消息中"、"正在识别屏幕"、"已自动回复")</li>
            <li><strong>底部小字</strong>:
              <ul>
                <li>微信在线/离线(微信没打开会显示离线)</li>
                <li>自动回复名单人数、黑名单人数</li>
                <li>今日触发次数、今日回复次数、命中率</li>
              </ul>
            </li>
          </ul>
          <p><strong>能做什么</strong>:</p>
          <ul>
            <li><strong>开始运行</strong> 按钮:点一下,软件开始识别消息</li>
            <li><strong>停止运行</strong> 按钮(运行中才会出现):点一下,软件停止识别</li>
            <li><strong>立即回复</strong> 按钮:不等待,马上强制触发一次自动回复(也可以按 <kbd>Ctrl</kbd> + <kbd>回车</kbd>)</li>
          </ul>
          <p><strong>实时事件流</strong>:屏幕中央会滚动显示最近 8 条事件,比如"收到消息"、"已自动回复"、"跳过:黑名单"等。</p>

          <h4 class="help-h3">2. 规则</h4>
          <p><strong>作用</strong>:自定义哪些消息要自动回复、什么时间段才回复。</p>
          <p><strong>关键词触发</strong>:</p>
          <ul>
            <li>打开开关后,只要对方消息<strong>包含</strong>你设置的关键词,就<strong>立刻用你设置的回复</strong>回复(不走人工智能思考,直接发)</li>
            <li>适合固定话术(比如"亲,详情请加微信 xxx")</li>
            <li>添加方式:在输入框输入关键词 + 回复内容,点"添加"</li>
          </ul>
          <p><strong>严格白名单模式</strong>:</p>
          <ul>
            <li>默认关闭 = 给所有联系人自动回复</li>
            <li>打开后 = <strong>只有</strong>名单里的联系人会被自动回复,其他一律不回复</li>
          </ul>
          <p><strong>工作时段</strong>:</p>
          <ul>
            <li>打开后,只在指定时间段自动回复(比如 9:00 - 22:00)</li>
            <li>其他时间段<strong>不回复</strong>(避免深夜打扰别人)</li>
          </ul>

          <h4 class="help-h3">3. 人设</h4>
          <p><strong>作用</strong>:选择人工智能的说话风格。</p>
          <p><strong>能看到什么</strong>:多张卡片,每张卡片是一个风格:</p>
          <ul>
            <li><strong>专业客服</strong>:礼貌、正式、回答详细</li>
            <li><strong>热情销售</strong>:积极主动、推荐产品</li>
            <li><strong>温柔朋友</strong>:亲切自然、像朋友聊天</li>
            <li>(根据软件版本可能还有更多)</li>
          </ul>
          <p><strong>怎么用</strong>:点击你想要的卡片,卡片会高亮,就选好了。</p>

          <h4 class="help-h3">4. 资料(知识库)</h4>
          <p><strong>作用</strong>:查看人工智能"学过"的知识。</p>
          <ul>
            <li>这些资料是从"素材"页面上传图片和文件后,人工智能自动学到的</li>
            <li>列表显示学到的"问题 → 答案"对</li>
            <li>标"自动学习"的是从素材学的,标"手动"的是手动添加的</li>
            <li>空的就去"素材"页上传文件让它学</li>
          </ul>
          <p><strong>刷新按钮</strong>:重新读取一遍资料。</p>

          <h4 class="help-h3">5. 素材</h4>
          <p><strong>作用</strong>:上传图片和文件,让人工智能学习。</p>
          <p><strong>怎么用</strong>:</p>
          <ol>
            <li>点击"上传素材"按钮</li>
            <li>选择一个或多个文件(图片、文档、表格等常见文件都行)</li>
            <li>等几秒,显示"已学习 X 个素材"就成功了</li>
            <li>学完之后,人工智能回复时就能用到这些资料</li>
          </ol>
          <p><strong>删除</strong>:点击素材卡片上的"删除"按钮就能移除。</p>

          <h4 class="help-h3">6. 自动回复名单(白名单)</h4>
          <p><strong>作用</strong>:设置哪些联系人的消息需要自动回复。</p>
          <p><strong>默认</strong>:软件自带 3 个示例联系人(可改成你自己的)</p>
          <p><strong>添加新联系人</strong>:</p>
          <ol>
            <li>在输入框输入联系人名字(必须和微信里的名字<strong>完全一致</strong>)</li>
            <li>点"添加"</li>
            <li>点"保存"</li>
          </ol>
          <p><strong>删除</strong>:点击联系人旁边的"删除"按钮</p>
          <p><strong>重要提醒</strong>:</p>
          <ul>
            <li>只有名单里的联系人才会被自动回复</li>
            <li>名字必须<strong>精确匹配</strong>,比如微信里是"张三",名单也要写"张三",不能写"张"</li>
          </ul>

          <h4 class="help-h3">7. 黑名单</h4>
          <p><strong>作用</strong>:设置哪些联系人<strong>永远不自动回复</strong>(直接跳过)。</p>
          <p>和"自动回复名单"的区别:</p>
          <ul>
            <li><strong>自动回复名单</strong>:只回这些人</li>
            <li><strong>黑名单</strong>:<strong>永远不</strong>回这些人(优先级最高)</li>
          </ul>
          <p>适合:竞争对手、骚扰用户、不想回复的联系人。</p>

          <h4 class="help-h3">8. 购买套餐</h4>
          <p><strong>作用</strong>:购买或续费软件使用时长。</p>
          <p><strong>怎么买</strong>:</p>
          <ol>
            <li>选择套餐(月卡 / 季卡 / 年卡)</li>
            <li>点"立即购买"</li>
            <li>用微信扫描弹出的二维码付款</li>
            <li>付款成功后套餐自动激活</li>
          </ol>
          <p><strong>套餐价格</strong>和时长由卖家设定。</p>
          <p><strong>重要提示</strong>:</p>
          <ul>
            <li>套餐激活后,所有功能都能用</li>
            <li><strong>不限制回复信息条数</strong>(没有"每天只能回 X 条"的限制)</li>
            <li>套餐都是<strong>月卡制</strong>(按月、季、年),<strong>不需要按条数充值</strong></li>
          </ul>

          <h4 class="help-h3">9. 设置</h4>
          <p><strong>作用</strong>:调整软件的各种参数。</p>
          <p><strong>主题</strong>:</p>
          <ul>
            <li><strong>亮</strong>:白底,适合白天</li>
            <li><strong>暗</strong>:黑底,适合晚上保护眼睛</li>
            <li><strong>跟随</strong>:跟随系统设置自动切换</li>
          </ul>
          <p><strong>我的昵称</strong>:</p>
          <ul>
            <li>在群里,你希望别人 @ 你的名字(比如"小李"、"小王")</li>
            <li>设置后,群里只有 @ 你的消息才会回复</li>
            <li>留空 = 群里所有消息都不回复</li>
          </ul>
          <p><strong>自动发送</strong>:</p>
          <ul>
            <li><strong>开</strong>:人工智能回复后<strong>自动发送</strong>(默认)</li>
            <li><strong>关</strong>:人工智能回复后<strong>不发送</strong>,需要你手动确认</li>
          </ul>
          <p><strong>快捷键</strong>:</p>
          <ul>
            <li><kbd>Ctrl</kbd> + <kbd>回车</kbd>:在任何页面按一下,立即触发自动回复(不用点按钮)</li>
          </ul>
          <p><strong>服务连接</strong>:</p>
          <ul>
            <li>点"测试连接",检查软件能不能正常连接服务器</li>
          </ul>
          <p><strong>关于</strong>:</p>
          <ul>
            <li>软件版本号</li>
          </ul>
          <p><strong>帮助</strong>:</p>
          <ul>
            <li>就是你现在看到的这个页面</li>
          </ul>

          <h4 class="help-h3">10. 关闭软件</h4>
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

          <!-- 六、套餐说明 -->
          <h3 class="help-h2">六、套餐说明</h3>
          <p><strong>套餐制度</strong>:</p>
          <ul>
            <li>软件采用<strong>月卡制</strong>(按月、季、年购买)</li>
            <li><strong>不限制</strong>回复信息条数(没有额度、没有"每天只能回 X 条"的限制)</li>
            <li>套餐到期前,所有功能正常使用;到期后需要续费</li>
          </ul>
          <p><strong>月卡、季卡、年卡的区别</strong>:</p>
          <ul>
            <li><strong>月卡</strong>:1 个月,适合短期试用</li>
            <li><strong>季卡</strong>:3 个月,有优惠</li>
            <li><strong>年卡</strong>:12 个月,最划算</li>
          </ul>
          <p>具体价格看"购买套餐"页面。</p>
          <p><strong>套餐状态</strong>:</p>
          <p>顶部小图标显示当前套餐:</p>
          <ul>
            <li><strong>绿色圆点 + "月卡 剩余 X 天"</strong>:正常</li>
            <li><strong>黄色感叹号 + "未激活"</strong>:没激活或已到期,所有回复都是兜底回复(不是人工智能)</li>
          </ul>

          <hr class="help-hr" />

          <!-- 七、常见问题 -->
          <h3 class="help-h2">七、常见问题</h3>

          <h4 class="help-h3">1. 软件显示"微信离线"怎么办?</h4>
          <ul>
            <li>检查微信是否打开了</li>
            <li>检查微信窗口是否被最小化</li>
            <li>把微信窗口拉大(至少 <strong>800 × 600</strong> 像素),否则软件找不到聊天窗口</li>
          </ul>

          <h4 class="help-h3">2. 微信窗口太小,自动提示我拉大?</h4>
          <p>是的。如果你的微信窗口小于 800 × 600,软件识别不到聊天区域,会在工作台提示你把窗口拉大。</p>

          <h4 class="help-h3">3. 对方收不到回复?</h4>
          <ul>
            <li>检查对方名字是否在"自动回复名单"里</li>
            <li>检查对方是否在"黑名单"里</li>
            <li>检查软件是否处于"开始运行"状态</li>
            <li>检查套餐是否到期</li>
          </ul>

          <h4 class="help-h3">4. 怎么让回复更准确?</h4>
          <ul>
            <li>上传相关素材到"素材"页(产品介绍、常见问题等),让软件学习</li>
            <li>在"人设"页选择合适的说话风格</li>
            <li>添加"关键词触发"规则,固定话术走快捷回复</li>
          </ul>

          <h4 class="help-h3">5. 软件会泄露我的聊天记录吗?</h4>
          <p><strong>不会</strong>。所有数据(知识库、聊天记录、文件)都存在你电脑本地。服务器只负责账号授权,不存你的聊天内容。</p>

          <h4 class="help-h3">6. 软件会偷偷操作微信吗?</h4>
          <p><strong>不会</strong>。软件不会修改微信、不会注入代码、不会读取你的微信账号密码。所有操作都通过真实的鼠标和键盘完成,和您自己点击是一样的。</p>

          <hr class="help-hr" />

          <!-- 八、数据与隐私 -->
          <h3 class="help-h2">八、数据与隐私</h3>
          <ul>
            <li><strong>本地存储</strong>:知识库、聊天记录、上传的素材都存在你电脑本地</li>
            <li><strong>云端只管授权</strong>:注册、登录、有效期、支付信息存在云端(用于验证你买了套餐)</li>
            <li><strong>不上传聊天内容</strong>:你的微信消息不会被传到服务器</li>
            <li><strong>不挂钩任何程序</strong>(英文术语叫 hook):不修改微信客户端,不挂钩、不注入,合规安全</li>
            <li><strong>完全模拟人类操作</strong>:所有自动化操作都是通过真实的鼠标和键盘完成</li>
          </ul>

          <hr class="help-hr" />

          <!-- 九、关于 -->
          <h3 class="help-h2">九、关于</h3>
          <p>微客AI助手 v5.4.0</p>
          <p class="help-foot">如有问题,联系软件卖家或客服。</p>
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
/* 老板 8/26 17:19 拍板: 对勾必须左对齐到上面的输入框左边缘 */
.auth-remember {
  display: inline-flex;  /* 关键: 不撑满容器, 内容宽, 整组自然左对齐到 input 左边缘 */
  align-items: center; gap: 6px;
  font-size: 13px; color: #4b5563;
  margin: 8px 0; cursor: pointer; user-select: none;
}
.auth-remember input[type="checkbox"] {
  width: 16px; height: 16px; cursor: pointer;
  accent-color: var(--brand-500, #06b6d4);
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
.auth-forgot {
  text-align: right; margin: -4px 0 8px; font-size: 13px;
}
.auth-forgot a {
  color: #06b6d4; cursor: pointer; text-decoration: none;
}
.auth-forgot a:hover { text-decoration: underline; }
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

/* 老板 8/26 12:59 拍板: 未激活横幅 (所有回复均为兜底, 非 AI) */
.license-banner {
  display: flex; align-items: center; gap: 10px;
  margin: 8px 16px 0;
  padding: 10px 14px;
  background: #fffbeb;
  border: 1px solid #fcd34d;
  border-radius: 10px;
  font-size: 13px;
  color: #92400e;
}
.license-banner-icon {
  flex-shrink: 0;
  width: 20px; height: 20px;
  display: flex; align-items: center; justify-content: center;
  background: #f59e0b; color: #fff;
  border-radius: 50%;
  font-weight: 700; font-size: 13px;
}
.license-banner-text { flex: 1; line-height: 1.5; }
.license-banner-text strong { color: #b45309; }
.license-banner-btn {
  flex-shrink: 0;
  padding: 6px 16px;
  background: #f59e0b; color: #fff;
  border: none; border-radius: 8px;
  font-size: 13px; font-weight: 600;
  cursor: pointer;
  transition: background 0.15s;
}
.license-banner-btn:hover { background: #d97706; }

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
/* 老板 8/27 17:14+ 拍板: 徽章改为简洁"账号"按钮 */
.account-badge {
  display: flex; align-items: center; gap: 6px;
}
.badge-account-btn {
  padding: 4px 14px; font-size: 13px; font-weight: 600;
  background: rgba(6, 182, 212, 0.12); color: #06b6d4;
  border: 1px solid rgba(6, 182, 212, 0.3);
  border-radius: 999px; cursor: pointer; line-height: 1.4;
  transition: all 0.15s;
}
.badge-account-btn:hover {
  background: #06b6d4; color: #fff;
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
  background: rgba(6, 182, 212, 0.08);
  padding: 2px 8px;
  border-radius: 4px;
}
.ok-text { color: #10b981 !important; font-weight: 600 !important; }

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
  .home { display: flex; flex-direction: column; flex: 1; min-height: 0; }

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

  /* v5.3 CURRENT FLOW 时间线 - 老板 8/26 16:46+ 拍板: 扩大窗口 (180→360) */
  .flow {
    background: var(--card); border-radius: var(--radius); padding: 10px 14px; margin-bottom: 14px;
    max-height: 360px; overflow-y: auto;
  }
  /* v5.3.3 老板 16:46+ 拍板 A: 实时事件流为主区, 不限 max */
  .flow-main {
    flex: 1; min-height: 280px; max-height: none; margin-bottom: 10px;
  }

  /* v5.3.3 状态条 (对标 .NET WinForms 状态栏) */
  .status-bar {
    display: flex; align-items: center; gap: 8px; flex-wrap: wrap;
    padding: 8px 12px; font-size: 12px; color: var(--text-2);
    background: var(--card); border-radius: var(--radius); margin-bottom: 12px;
    border-top: 1px solid var(--border-color, #e5e7eb);
  }
  .status-bar-item { display: inline-flex; align-items: center; gap: 5px; }
  .status-bar-sep { color: var(--text-3, #cbd5e1); font-weight: 300; }
  .status-bar .dot { width: 6px; height: 6px; border-radius: 50%; display: inline-block; }
  .status-bar .dot.ok { background: #10b981; }
  .status-bar .dot.off { background: #ef4444; }

  /* v5.3.3 规则系统样式 */
  .rules-section { display: flex; flex-direction: column; gap: 12px; }
  .rule-card {
    background: var(--card); border-radius: var(--radius); padding: 14px 16px;
    border: 1px solid var(--border-color, #e5e7eb);
  }
  .rule-card-head {
    display: flex; align-items: center; gap: 10px; margin-bottom: 8px;
  }
  .rule-card-icon { color: var(--brand-500, #06b6d4); display: inline-flex; }
  .rule-card-title { font-size: 15px; font-weight: 600; flex: 1; }
  .rule-card-desc { font-size: 13px; color: var(--text-2); margin: 4px 0 10px; }
  /* 开关 */
  .rule-switch { position: relative; display: inline-block; width: 36px; height: 20px; cursor: pointer; }
  .rule-switch input { opacity: 0; width: 0; height: 0; }
  .rule-switch-slider {
    position: absolute; inset: 0; background: #cbd5e1; border-radius: 999px;
    transition: 0.2s;
  }
  .rule-switch-slider::before {
    content: ""; position: absolute; width: 16px; height: 16px;
    left: 2px; top: 2px; background: #fff; border-radius: 50%; transition: 0.2s;
  }
  .rule-switch input:checked + .rule-switch-slider { background: var(--brand-500, #06b6d4); }
  .rule-switch input:checked + .rule-switch-slider::before { transform: translateX(16px); }
  /* 关键词列表 */
  .rule-list { display: flex; flex-direction: column; gap: 6px; margin-bottom: 10px; }
  .rule-list-item {
    display: flex; align-items: center; gap: 8px;
    padding: 8px 10px; background: var(--bg-page, #f8fafc);
    border-radius: var(--radius-sm, 6px); font-size: 13px;
  }
  .rule-list-key { font-weight: 600; color: var(--brand-500, #06b6d4); white-space: nowrap; }
  .rule-list-arrow { color: var(--text-3, #94a3b8); }
  .rule-list-val { flex: 1; color: var(--text-1); overflow: hidden; text-overflow: ellipsis; }
  .rule-del {
    width: 22px; height: 22px; border: none; background: transparent;
    color: var(--text-3); font-size: 18px; line-height: 1;
    border-radius: 50%; cursor: pointer; transition: 0.15s;
  }
  .rule-del:hover { background: #fee2e2; color: #ef4444; }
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
  .rule-input:focus { border-color: var(--brand-500, #06b6d4); }
  .rule-input-time { width: 110px; }
  .rule-warn {
    font-size: 12px; color: #92400e; background: #fef3c7;
    padding: 8px 10px; border-radius: var(--radius-sm, 6px);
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

  .section-title { font-size: 14px; font-weight: 600; margin-bottom: 10px; }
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
    color: var(--brand-500, #06b6d4);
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
    border-left: 3px solid var(--brand-500, #06b6d4);
  }
  .help-h2 {
    font-size: 16px !important;
    font-weight: 700 !important;
    margin: 24px 0 10px !important;
    color: var(--text-primary, #111) !important;
    padding-bottom: 6px;
    border-bottom: 2px solid var(--brand-500, #06b6d4);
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
    background: rgba(245, 158, 11, 0.1);
    border-radius: 6px;
    border-left: 3px solid #f59e0b;
    font-weight: 500;
  }
  .help-foot {
    text-align: center;
    color: var(--text-secondary, #666);
    font-size: 12px;
    margin-top: 20px;
  }
</style>
