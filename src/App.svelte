<script>
  // 生产版 UI v5.2 - 极简 + 全中文 + 状态提示 + 屏幕校准 + 立即回复
  // 老板 8/24 23:16+ 拍执行
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { open } from "@tauri-apps/plugin-dialog";
  import Icon from "./icons.svelte";
  import "./styles/tokens.css";

  // ── 核心状态 ──
  let running = $state(false);          // 音频监听是否运行
  let statusKind = $state("idle");      // working/success/warn/error/idle
  let statusText = $state("正在启动...");
  let wechatOk = $state(false);         // 微信已检测
  let calibText = $state("屏幕校准中...");
  let wechatPids = $state([]);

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
  let uploadBusy = $state(false);
  let uploadNote = $state("");

  // ── 设置 ──
  let autoSend = $state(true);
  let settingNote = $state("");

  // 状态事件监听 (后端 emit "bot-status")
  async function initStatus() {
    await listen("bot-status", (e) => {
      const ev = e.payload;
      statusKind = (ev.kind || "idle").toLowerCase();
      statusText = ev.text || "";
      // 已回复 → 记入最近回复 (但需要 chat, 后端没带, 简单加时间戳)
    });
  }

  async function refreshWechat() {
    wechatPids = await invoke("find_wechat_pids");
    wechatOk = wechatPids.length > 0;
  }

  async function calibrate() {
    calibText = "正在校准屏幕...";
    try {
      const r = await invoke("calibrate_screen");
      calibText = `屏幕校准成功 · 微信窗口 ${r.width}×${r.height}`;
    } catch (e) {
      calibText = "未检测到微信，请先打开微信";
    }
    await refreshWechat();
  }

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

  async function testConnect() {
    try {
      await invoke("hello");
      settingNote = "服务已连接";
    } catch (e) { settingNote = "连接失败: " + e; }
  }

  // ── 启动初始化 ──
  $effect(() => {
    initStatus();
    loadPersonas();
    loadKb();
    refreshMedia();
    loadWhitelist();
    // 启动自动校准 (静默)
    calibrate();
    // 轮询微信检测 + 尺寸变化提示
    setInterval(async () => {
      await refreshWechat();
      const changed = await invoke("check_rect_changed");
      if (changed && running) {
        statusKind = "warn";
        statusText = "微信窗口已变化，建议重新校准";
      }
    }, 5000);
  });
</script>

<main>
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
  </header>

  {#if page === "home"}
    <!-- 工作台: 状态 + 主操作 -->
    <section class="home">
      <!-- 当前状态 (大字) -->
      <div class="status-banner" class:kind={statusKind}>
        <span class="status-dot" class:kind={statusKind}></span>
        <span class="status-text">{statusText}</span>
      </div>

      <!-- 主操作按钮 -->
      <div class="actions">
        {#if running}
          <button class="btn btn-danger" onclick={stopAudio}><Icon name="stop" size={16} /> 停止运行</button>
        {:else}
          <button class="btn btn-primary" onclick={startAudio}><Icon name="play" size={16} /> 开始运行</button>
        {/if}
        <button class="btn btn-secondary" onclick={runNow}><Icon name="send" size={16} /> 立即回复</button>
        <button class="btn btn-secondary" onclick={calibrate}><Icon name="refresh" size={16} /> 屏幕校准</button>
      </div>

      <!-- 运行信息 (轻量) -->
      <div class="info-grid">
        <div class="info-item">
          <span class="dot" class:ok={wechatOk} class:off={!wechatOk}></span>
          <span>微信 {wechatOk ? `已检测 (${wechatPids.length} 个)` : "未检测到"}</span>
        </div>
        <div class="info-item">
          <span class="dot ok"></span>
          <span>屏幕识别 已就绪</span>
        </div>
        <div class="info-item">
          <span class="dot" class:ok={true} class:off={false}></span>
          <span>名单 {whitelist.length} 人</span>
        </div>
        <div class="info-item">
          <span class="dot" class:ok={false} class:off={true}></span>
          <span>{calibText}</span>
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

  {:else if page === "settings"}
    <section>
      <div class="section-title">设置</div>
      <div class="card">
        <div class="setting-row">
          <span>自动发送</span>
          <span class="hint">开启后 AI 回复自动发送，关闭后需要手动确认</span>
          <button class="toggle {autoSend ? 'on' : ''}" onclick={() => autoSend = !autoSend}>
            {autoSend ? "开" : "关"}
          </button>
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

  <!-- 底部功能入口 (5 个) -->
  <nav class="bottom-nav">
    <button class:active={page === "home"} onclick={() => page = "home"}><Icon name="home" size={18} />工作台</button>
    <button class:active={page === "persona"} onclick={() => page = "persona"}><Icon name="persona" size={18} />人设</button>
    <button class:active={page === "kb"} onclick={() => page = "kb"}><Icon name="book" size={18} />资料</button>
    <button class:active={page === "media"} onclick={() => page = "media"}><Icon name="folder" size={18} />素材</button>
    <button class:active={page === "whitelist"} onclick={() => page = "whitelist"}><Icon name="shield" size={18} />名单</button>
    <button class:active={page === "settings"} onclick={() => page = "settings"}><Icon name="gear" size={18} />设置</button>
  </nav>
</main>

<style>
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
</style>
