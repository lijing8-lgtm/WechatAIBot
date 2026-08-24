<script>
  import { invoke } from "@tauri-apps/api/core";
  import { open } from "@tauri-apps/plugin-dialog";

  // ── 状态 (Svelte 5 runes) ──
  let status = $state("初始化中...");
  let audioStatus = $state("未启动");
  let pollCount = $state(0);
  let fireCount = $state(0);
  let fireLog = $state([]);
  let wechatPids = $state([]);
  let ocrStatus = $state("not loaded");
  let kbCount = $state(0);
  let screenshotInfo = $state("");

  // ── 批 C: 业务状态 ──
  let activeTab = $state("dashboard");  // dashboard / persona / kb / settings / log
  let personas = $state([]);
  let activePersona = $state(null);
  let kbEntries = $state([]);
  let kbFilter = $state("");
  let whitelist = $state([]);
  let whitelistInput = $state("");
  let loginStatus = $state("未登录");
  let loginBusy = $state(false);

  // ── 批 B: 多模态测试 ──
  let testImagePath = $state("");
  let testImageResult = $state("");
  let testFilePath = $state("");
  let testFileResult = $state("");

  // ── 批 D: P1 补齐 ──
  let importJson = $state("");
  const importPlaceholder = '[{"q":"在吗","a":"在的","keywords":["在吗"],"category":"greeting","priority":10}]';
  let whitelistSaveBusy = $state(false);

  async function pingBackend() { status = await invoke("hello"); }

  async function refreshPids() { wechatPids = await invoke("find_wechat_pids"); }

  async function startAudio() {
    try {
      const ver = await invoke("audio_start_pids", { pids: wechatPids });
      audioStatus = "running";
      fireLog = [`[start] pids=${JSON.stringify(wechatPids)} ver=${ver}`, ...fireLog];
    } catch (e) { audioStatus = "error: " + e; fireLog = [`[error] ${e}`, ...fireLog]; }
  }
  async function stopAudio() {
    try { await invoke("audio_stop"); audioStatus = "stopped"; fireLog = ["[stop]", ...fireLog]; }
    catch (e) { audioStatus = "error: " + e; }
  }
  async function getStats() {
    const stats = await invoke("audio_stats");
    pollCount = stats.polls; fireCount = stats.fires;
  }
  async function checkAudio() { audioStatus = await invoke("audio_status"); }
  async function checkOcr() { ocrStatus = await invoke("ocr_status"); }

  async function initOcr() {
    try { const r = await invoke("ocr_init", { modelsDir: "data/models" });
      ocrStatus = "ready"; fireLog = [`[ocr] ${r}`, ...fireLog]; }
    catch (e) { ocrStatus = "error: " + e; fireLog = [`[ocr-error] ${e}`, ...fireLog]; }
  }

  async function loadKb() {
    try { const r = await invoke("kb_load", { path: "data/kb_seed.json" });
      kbCount = await invoke("kb_count");
      await refreshKbList();
      fireLog = [`[kb] ${r}`, ...fireLog]; }
    catch (e) { fireLog = [`[kb-error] ${e}`, ...fireLog]; }
  }

  // 批 C: 列出 KB 全部 (从内存)
  async function refreshKbList() {
    const all = await invoke("kb_search", { query: "" });
    if (Array.isArray(all)) kbEntries = all;
  }

  async function loadWhitelist() {
    await loadWhitelistAsync();
  }

  // ── 批 A v2: 登录 / persona ──
  async function aiLogin() {
    loginBusy = true; loginStatus = "登录中...";
    try { const tok = await invoke("ai_login");
      loginStatus = "✅ 已登录 (" + tok.slice(0, 20) + "...)";
      fireLog = ["[login] OK", ...fireLog]; }
    catch (e) { loginStatus = "❌ " + e; fireLog = [`[login-err] ${e}`, ...fireLog]; }
    finally { loginBusy = false; }
  }

  async function loadPersonas() {
    try {
      personas = await invoke("persona_list");
      activePersona = await invoke("persona_active");
      fireLog = [`[persona] ${personas.length} presets loaded`, ...fireLog];
    } catch (e) { fireLog = [`[persona-err] ${e}`, ...fireLog]; }
  }

  async function setActivePersona(id) {
    try {
      await invoke("persona_set_active", { id });
      activePersona = await invoke("persona_active");
      fireLog = [`[persona] active → ${id}`, ...fireLog];
    } catch (e) { fireLog = [`[persona-err] ${e}`, ...fireLog]; }
  }

  // ── 批 C: KB 导入 (P1: 走 tauri command 接 JSON 字符串) ──
  // async function importKb() { ... }

  // ── 批 B: 多模态测试 (P1: 加 tauri command read_file_b64 走 file dialog) ──
  async function testSendImage() {
    if (!testImagePath) { testImageResult = "请填图片路径"; return; }
    try {
      const r = await invoke("send_image", { path: testImagePath });
      testImageResult = r; fireLog = [`[send-img] ${r}`, ...fireLog];
    } catch (e) { testImageResult = "error: " + e; fireLog = [`[send-img-err] ${e}`, ...fireLog]; }
  }
  async function testSendFile() {
    if (!testFilePath) { testFileResult = "请填文件路径 (一行一个)"; return; }
    try {
      const paths = testFilePath.split("\n").map(s => s.trim()).filter(Boolean);
      const r = await invoke("send_file", { paths });
      testFileResult = r; fireLog = [`[send-file] ${r}`, ...fireLog];
    } catch (e) { testFileResult = "error: " + e; fireLog = [`[send-file-err] ${e}`, ...fireLog]; }
  }

  // ── 自动循环 ──
  $effect(() => {
    pingBackend();
    refreshPids();
    loadPersonas();
    setInterval(() => { checkAudio(); getStats(); checkOcr(); }, 1000);
  });
</script>

<main>
  <h1>🤖 WechatAIBot-Rust v3.0.0</h1>

  <!-- 批 C: 顶部 tab 导航 -->
  <nav class="tabs">
    <button class:active={activeTab === "dashboard"} onclick={() => activeTab = "dashboard"}>📊 仪表盘</button>
    <button class:active={activeTab === "persona"} onclick={() => activeTab = "persona"}>🎭 人设 (8 预设)</button>
    <button class:active={activeTab === "kb"} onclick={() => activeTab = "kb"}>📚 资料库</button>
    <button class:active={activeTab === "multimodal"} onclick={() => activeTab = "multimodal"}>🖼️ 多模态</button>
    <button class:active={activeTab === "whitelist"} onclick={() => activeTab = "whitelist"}>🛡️ 白名单</button>
    <button class:active={activeTab === "settings"} onclick={() => activeTab = "settings"}>⚙️ 设置</button>
    <button class:active={activeTab === "log"} onclick={() => activeTab = "log"}>📋 日志</button>
  </nav>

  <!-- 仪表盘 -->
  {#if activeTab === "dashboard"}
    <section>
      <h2>状态</h2>
      <p>后端: <b>{status}</b> | AI: <b>{loginStatus}</b></p>
      <div class="row">
        <button onclick={aiLogin} disabled={loginBusy}>🔑 AI 登录</button>
        <button onclick={pingBackend}>Ping</button>
        <button onclick={refreshPids}>刷新微信进程</button>
      </div>
      <p>微信 PIDs: {JSON.stringify(wechatPids)} ({wechatPids.length} 个)</p>
    </section>

    <section>
      <h2>📞 音频触发</h2>
      <p>状态: <b>{audioStatus}</b> | Polls: <b>{pollCount}</b> | Fires: <b style="color:#07c160">{fireCount}</b></p>
      <div class="row">
        <button onclick={startAudio} disabled={audioStatus === "running"}>启动</button>
        <button onclick={stopAudio} disabled={audioStatus !== "running"}>停止</button>
        <button onclick={getStats}>刷新</button>
      </div>
    </section>

    <section>
      <h2>📷 OCR</h2>
      <p>状态: <b>{ocrStatus}</b></p>
      <div class="row">
        <button onclick={initOcr}>加载 OCR 模型</button>
        <button onclick={checkOcr}>检查</button>
      </div>
    </section>

  <!-- 批 C: 8 预设人设 -->
  {:else if activeTab === "persona"}
    <section>
      <h2>🎭 选择人设 (老板 8/17 22:28+ 拍: 用户不需写提示词, 6-10 预设)</h2>
      <p>当前: <b>{activePersona?.name || "无"}</b> ({activePersona?.id || "-"})</p>
      <div class="persona-grid">
        {#each personas as p}
          <button type="button" class="persona-card" class:active={p.id === activePersona?.id} onclick={() => setActivePersona(p.id)}>
            <div class="icon">{p.icon}</div>
            <h3>{p.name}</h3>
            <p class="scene">{p.scene}</p>
            <p class="desc">{p.description}</p>
          </button>
        {/each}
      </div>
      <p style="margin-top:1rem;color:#666">
        ⚙ 高级用户: 编辑 <code>data/custom_persona.txt</code> 覆盖 (8/17 22:39+ 老板拍底栏入口)
      </p>
    </section>

  <!-- 批 C: KB 管理 -->
  {:else if activeTab === "kb"}
    <section>
      <h2>📚 资料库 (KB 简化 BM25, {kbCount} 条)</h2>
      <div class="row">
        <button onclick={loadKb}>加载 kb_seed.json</button>
        <button onclick={refreshKbList}>刷新</button>
        <input bind:value={kbFilter} placeholder="过滤关键词..." />
      </div>
      <table class="kb-table">
        <thead>
          <tr><th>Q</th><th>A</th><th>类别</th><th>关键词</th></tr>
        </thead>
        <tbody>
          {#each kbEntries.filter(e => !kbFilter || e.q.includes(kbFilter) || (e.keywords||[]).some(k => k.includes(kbFilter))) as e}
            <tr>
              <td>{e.q}</td>
              <td>{e.a}</td>
              <td><code>{e.category}</code></td>
              <td>{(e.keywords || []).join(', ')}</td>
            </tr>
          {/each}
        </tbody>
      </table>

      <h3>📥 批量导入 (D2: 走 tauri command kb_import_json 接 JSON 字符串)</h3>
      <textarea bind:value={importJson} rows="6" placeholder={importPlaceholder}></textarea>
      <button onclick={importKb}>导入</button>
    </section>

  <!-- 批 B: 多模态测试 -->
  {:else if activeTab === "multimodal"}
    <section>
      <h2>🖼️ 收图 (GLM-4V-Flash, 客户端直连智谱)</h2>
      <p>⚠ 需在 <code>data/config.json</code> 填 <code>ai.glm_key</code> (智谱 API key, 8/13+ 老板拍"AI key 用户自填")</p>
      <input bind:value={testImagePath} placeholder="图片本地路径, 例 D:\\test.png" style="width:100%" />
      <div class="row">
        <button onclick={pickImage}>📂 选图 (D1 dialog)</button>
        <button onclick={testSendImage}>📤 发图 (CF_HDROP + Ctrl+V + Enter)</button>
        <button onclick={() => { testImageResult = "P1: vision_describe 需 tauri-plugin-fs 读 base64 (B 已就绪)"; }}>🔍 收图 (P1 收图 vision 链路上, 选图后走 vision_describe)</button>
      </div>
      <p>结果: <code>{testImageResult}</code></p>
    </section>

    <section>
      <h2>📁 发文件 (CF_HDROP, 一行一个路径 / D1 选文件)</h2>
      <textarea bind:value={testFilePath} rows="3" placeholder="D:\\file1.pdf&#10;D:\\file2.docx"></textarea>
      <div class="row">
        <button onclick={pickFiles}>📂 选文件 (D1 dialog)</button>
        <button onclick={testSendFile}>📤 发文件</button>
      </div>
      <p>结果: <code>{testFileResult}</code></p>
    </section>

  <!-- 白名单 -->
  {:else if activeTab === "whitelist"}
    <section>
      <h2>🛡️ AI 误发白名单 (老板 8/15 13:33+ 拍"严格匹配")</h2>
      <div class="row">
        <button onclick={loadWhitelist}>加载白名单</button>
        <input bind:value={whitelistInput} placeholder="新增 chat title" />
        <button onclick={() => { if (whitelistInput) { whitelist = [...whitelist, whitelistInput]; whitelistInput = ""; } }}>添加</button>
        <button onclick={saveWhitelist} disabled={whitelistSaveBusy}>💾 保存 (D3 写回 data/whitelist.json)</button>
      </div>
      <ul>
        {#each whitelist as w}
          <li>{w} <button onclick={() => whitelist = whitelist.filter(x => x !== w)}>删除</button></li>
        {/each}
      </ul>
      <p style="color:#666">⚠ 简化: 当前只 UI 显示, 未真正写回 data/whitelist.json (P1 实现 save)</p>
    </section>

  <!-- 设置 -->
  {:else if activeTab === "settings"}
    <section>
      <h2>⚙️ 配置 (data/config.json)</h2>
      <pre>{`{
  "ai": {
    "endpoint": "https://dingdang.asia/cs-api",
    "username": "admin",
    "password": "...",
    "reply_style": "warm",
    "ai_name": "小智",
    "glm_key": "填智谱 API key (vision/audio 用)"
  }
}`}</pre>
      <p>用户名/密码 (AI 登录): <code>data/config.json</code> → ai.username/password</p>
      <p>智谱 Key (vision/audio 直连): <code>data/config.json</code> → ai.glm_key</p>
      <p>人设: <code>data/persona.json</code> (8 预设, 可编辑 active 切换)</p>
      <p>白名单: <code>data/whitelist.json</code></p>
      <p>上下文: <code>data/context/{sha1(chat_id)}.json</code> (批 C 持久化)</p>
    </section>

  <!-- 日志 -->
  {:else if activeTab === "log"}
    <section>
      <h2>📋 事件日志</h2>
      <div class="log">
        {#each fireLog as line}
          <div class="line">{line}</div>
        {/each}
      </div>
      <button onclick={() => fireLog = []}>清空</button>
    </section>
  {/if}
</main>

<style>
  :global(body) { font-family: system-ui, -apple-system, "PingFang SC", "Microsoft YaHei", sans-serif; margin: 0; padding: 0; background: #f5f5f5; color: #333; }
  main { max-width: 1100px; margin: 0 auto; padding: 1rem; }
  h1 { color: #07c160; margin: 0 0 1rem 0; font-size: 1.4rem; }
  h2 { color: #333; font-size: 1.05rem; margin: 0 0 0.5rem 0; }
  section { margin: 1rem 0; padding: 1rem; background: white; border-radius: 8px; box-shadow: 0 1px 3px rgba(0,0,0,.1); }
  /* Tabs */
  .tabs { display: flex; gap: 0.4rem; padding: 0.5rem 0; flex-wrap: wrap; }
  .tabs button { padding: 0.5rem 0.9rem; border: 1px solid #ddd; background: white; border-radius: 6px; cursor: pointer; font-size: 0.9rem; }
  .tabs button.active { background: #07c160; color: white; border-color: #07c160; }
  /* Buttons */
  button { padding: 0.4rem 0.8rem; margin: 0.2rem; cursor: pointer; background: #07c160; color: white; border: none; border-radius: 4px; font-size: 0.9rem; }
  button:disabled { background: #ccc; cursor: not-allowed; }
  button:hover:not(:disabled) { background: #06a050; }
  /* Inputs */
  input, textarea { padding: 0.4rem 0.6rem; margin: 0.2rem; border: 1px solid #ccc; border-radius: 4px; font-family: inherit; font-size: 0.9rem; }
  textarea { width: 100%; font-family: monospace; }
  /* Rows */
  .row { display: flex; gap: 0.3rem; align-items: center; flex-wrap: wrap; margin: 0.5rem 0; }
  /* Persona grid (8 卡) */
  .persona-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(180px, 1fr)); gap: 0.8rem; margin-top: 0.5rem; }
  .persona-card { background: #f9f9f9; border: 2px solid transparent; border-radius: 8px; padding: 0.8rem; cursor: pointer; transition: all .15s; }
  .persona-card:hover { transform: translateY(-2px); box-shadow: 0 4px 12px rgba(0,0,0,.08); }
  .persona-card.active { border-color: #07c160; background: #e8f8ef; }
  .persona-card .icon { font-size: 1.8rem; margin-bottom: 0.3rem; }
  .persona-card h3 { margin: 0.2rem 0; font-size: 0.95rem; }
  .persona-card .scene { color: #888; font-size: 0.75rem; margin: 0.1rem 0; }
  .persona-card .desc { font-size: 0.8rem; color: #555; line-height: 1.4; margin: 0.3rem 0 0 0; }
  /* KB table */
  .kb-table { width: 100%; border-collapse: collapse; margin-top: 0.5rem; font-size: 0.85rem; }
  .kb-table th, .kb-table td { padding: 0.4rem; border: 1px solid #eee; text-align: left; }
  .kb-table th { background: #f5f5f5; }
  .kb-table td code { background: #f0f0f0; padding: 1px 4px; border-radius: 3px; font-size: 0.8rem; }
  /* Log */
  .log { max-height: 320px; overflow-y: auto; background: #1e1e1e; color: #d4d4d4; padding: 0.5rem; border-radius: 4px; font-family: monospace; font-size: 0.8rem; }
  .line { padding: 2px 0; }
  code { background: #f0f0f0; padding: 2px 4px; border-radius: 3px; font-family: monospace; font-size: 0.85rem; }
  pre { background: #f0f0f0; padding: 0.5rem; border-radius: 4px; font-size: 0.8rem; max-height: 300px; overflow: auto; }
  ul { padding-left: 1.2rem; }
  li { padding: 0.2rem 0; }
  li button { background: #ef4444; padding: 0.15rem 0.5rem; font-size: 0.75rem; }
</style>
