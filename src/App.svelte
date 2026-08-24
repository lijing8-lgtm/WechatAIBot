<script>
  import { invoke } from "@tauri-apps/api/core";

  let status = $state("初始化中...");
  let audioStatus = $state("未启动");
  let pollCount = $state(0);
  let fireCount = $state(0);
  let fireLog = $state([]);
  let wechatPids = $state([]);
  let ocrStatus = $state("not loaded");
  let kbCount = $state(0);
  let screenshotInfo = $state("");

  let testQuery = $state("在吗");
  let testAnswer = $state("");
  let testWhitelistChat = $state("李女士");
  let testWhitelistResult = $state("");

  async function pingBackend() {
    status = await invoke("hello");
  }

  async function checkAudio() {
    audioStatus = await invoke("audio_status");
  }

  async function refreshPids() {
    wechatPids = await invoke("find_wechat_pids");
  }

  async function startAudio() {
    try {
      const ver = await invoke("audio_start_pids", { pids: wechatPids });
      audioStatus = "running";
      fireLog = [`[start] pids=${JSON.stringify(wechatPids)} ver=${ver}`, ...fireLog];
    } catch (e) {
      audioStatus = "error: " + e;
      fireLog = [`[error] ${e}`, ...fireLog];
    }
  }

  async function stopAudio() {
    try {
      await invoke("audio_stop");
      audioStatus = "stopped";
      fireLog = [`[stop]`, ...fireLog];
    } catch (e) {
      audioStatus = "error: " + e;
    }
  }

  async function getStats() {
    const stats = await invoke("audio_stats");
    pollCount = stats.polls;
    fireCount = stats.fires;
  }

  async function initOcr() {
    try {
      const r = await invoke("ocr_init", { modelsDir: "data/models" });
      ocrStatus = "ready";
      fireLog = [`[ocr] ${r}`, ...fireLog];
    } catch (e) {
      ocrStatus = "error: " + e;
      fireLog = [`[ocr-error] ${e}`, ...fireLog];
    }
  }

  async function checkOcr() {
    ocrStatus = await invoke("ocr_status");
  }

  async function loadKb() {
    try {
      const r = await invoke("kb_load", { path: "data/kb_seed.json" });
      kbCount = await invoke("kb_count");
      fireLog = [`[kb] ${r}`, ...fireLog];
    } catch (e) {
      fireLog = [`[kb-error] ${e}`, ...fireLog];
    }
  }

  async function loadWhitelist() {
    try {
      const r = await invoke("wl_load", { path: "data/whitelist.json" });
      fireLog = [`[wl] ${r}`, ...fireLog];
    } catch (e) {
      fireLog = [`[wl-error] ${e}`, ...fireLog];
    }
  }

  async function testKb() {
    const r = await invoke("kb_search", { query: testQuery });
    if (r) {
      testAnswer = `Q: ${r.q} | A: ${r.a} | 类别: ${r.category}`;
    } else {
      testAnswer = "(没匹配到 KB)";
    }
  }

  async function testAi() {
    testAnswer = await invoke("ai_call", { query: testQuery });
  }

  async function testWl() {
    const r = await invoke("wl_check", { chatTitle: testWhitelistChat });
    testWhitelistResult = r ? "✅ 在白名单" : "❌ 不在白名单";
  }

  async function testScreenshot() {
    try {
      const r = await invoke("screenshot");
      screenshotInfo = `${r.width}x${r.height} (${(r.bytes/1024/1024).toFixed(2)} MB)`;
    } catch (e) {
      screenshotInfo = "error: " + e;
    }
  }

  let ocrResult = $state("");
  async function testOcr() {
    try {
      const r = await invoke("ocr_run_now");
      ocrResult = `识别 ${r.count} 行:\n` + r.lines.map(l => `  "${l.text}" (${l.confidence.toFixed(2)}) @(${l.x},${l.y})`).join("\n");
    } catch (e) {
      ocrResult = "error: " + e;
    }
  }

  let interval;
  $effect(() => {
    pingBackend();
    refreshPids();
    interval = setInterval(() => { checkAudio(); getStats(); checkOcr(); }, 1000);
    return () => clearInterval(interval);
  });
</script>

<main>
  <h1>🤖 WechatAIBot-Rust - 24h ✅</h1>

  <section>
    <h2>后端</h2>
    <p>状态: <b>{status}</b></p>
    <button onclick={pingBackend}>Ping</button>
    <button onclick={refreshPids}>刷新微信进程</button>
  </section>

  <section>
    <h2>📞 音频触发 (老板 8/18 01:35+ 拍 WechatAIBot.Trigger.Cpp.dll)</h2>
    <p>状态: <b>{audioStatus}</b> | Polls: <b>{pollCount}</b> | Fires: <b style="color:#07c160">{fireCount}</b></p>
    <p>微信 PIDs: {JSON.stringify(wechatPids)} ({wechatPids.length} 个)</p>
    <button onclick={startAudio} disabled={audioStatus === "running"}>启动</button>
    <button onclick={stopAudio} disabled={audioStatus !== "running"}>停止</button>
    <button onclick={getStats}>刷新</button>
  </section>

  <section>
    <h2>📷 OCR (ort-rs + 老板 v5 PaddleOCR v6 model.dat + 完整算法)</h2>
    <p>状态: <b>{ocrStatus}</b></p>
    <button onclick={initOcr}>加载 OCR 模型</button>
    <button onclick={checkOcr}>检查状态</button>
    <button onclick={testScreenshot}>测试截图</button>
    <button onclick={testOcr} disabled={ocrStatus !== "ready"}>跑完整 OCR</button>
    <p>截图: {screenshotInfo}</p>
    <details>
      <summary>OCR 识别结果</summary>
      <pre>{ocrResult}</pre>
    </details>
  </section>

  <section>
    <h2>📚 KB + AI (抄 v5 kb_engine + ai_reply 简化版)</h2>
    <p>KB 加载: <b>{kbCount} 条</b></p>
    <button onclick={loadKb}>加载 KB</button>
    <input bind:value={testQuery} placeholder="测试问题" />
    <button onclick={testKb}>查 KB</button>
    <button onclick={testAi}>调 AI</button>
    <p>结果: <code>{testAnswer}</code></p>
  </section>

  <section>
    <h2>🛡️ 白名单 (老板 8/15 13:33+ AI 误发白名单)</h2>
    <button onclick={loadWhitelist}>加载白名单</button>
    <input bind:value={testWhitelistChat} placeholder="chat title" />
    <button onclick={testWl}>检查</button>
    <p>结果: <b>{testWhitelistResult}</b></p>
  </section>

  <section>
    <h2>📋 事件日志</h2>
    <div class="log">
      {#each fireLog as line}
        <div class="line">{line}</div>
      {/each}
    </div>
  </section>

  <section>
    <h2>进度</h2>
    <ul>
      <li>✅ H0-2: Rust toolchain + Tauri 2.0 骨架</li>
      <li>✅ H2-6: FFI 调 WechatAIBot.Trigger.Cpp.dll (peak≥0.05, dur 80-800ms)</li>
      <li>✅ H6-12: OCR (ort-rs load-dynamic) + xcap 截图</li>
      <li>✅ H12-18: KB (简化 BM25) + AI 框架</li>
      <li>✅ H18-22: 白名单 + 模板匹配 (imageproc)</li>
      <li>✅ H22-24: OCR 完整化 (letterbox 640 + DB + CTC) + 4 大需求 #1 单实例</li>
    </ul>
  </section>
</main>

<style>
  main {
    font-family: system-ui, -apple-system, sans-serif;
    padding: 1rem;
    max-width: 1000px;
    margin: 0 auto;
    background: #f5f5f5;
  }
  section {
    margin: 1rem 0;
    padding: 1rem;
    background: white;
    border-radius: 8px;
    box-shadow: 0 1px 3px rgba(0,0,0,0.1);
  }
  h1 { color: #07c160; margin: 0 0 1rem 0; }
  h2 { color: #333; font-size: 1.05rem; margin: 0 0 0.5rem 0; }
  button {
    padding: 0.4rem 0.8rem;
    margin: 0.2rem;
    cursor: pointer;
    background: #07c160;
    color: white;
    border: none;
    border-radius: 4px;
    font-size: 0.9rem;
  }
  button:disabled { background: #ccc; cursor: not-allowed; }
  button:hover:not(:disabled) { background: #06a050; }
  input {
    padding: 0.3rem 0.5rem;
    margin: 0.2rem;
    border: 1px solid #ccc;
    border-radius: 4px;
  }
  .log {
    max-height: 200px;
    overflow-y: auto;
    background: #1e1e1e;
    color: #d4d4d4;
    padding: 0.5rem;
    border-radius: 4px;
    font-family: monospace;
    font-size: 0.8rem;
  }
  .line { padding: 2px 0; }
  code { background: #f0f0f0; padding: 2px 4px; border-radius: 2px; }
  pre { background: #f0f0f0; padding: 0.5rem; border-radius: 4px; font-size: 0.8rem; max-height: 200px; overflow-y: auto; }
  details summary { cursor: pointer; color: #666; }
</style>
