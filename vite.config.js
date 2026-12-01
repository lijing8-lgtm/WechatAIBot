import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// Tauri 2.0 Vite 配置
const host = process.env.TAURI_DEV_HOST;

export default defineConfig(async () => ({
  // P0 fix 老板 8/27 13:50+ 启动 ERR_CONNECTION_REFUSED:
  //   Tauri 2.0 release webview 加载 tauri:// 协议时, dist/index.html 绝对路径
  //   /assets/*.js 会被 fall back 到 frontendDist 解析为硬 URL, 但 webview2 不一定能解析.
  //   base: '' 让 vite 出相对路径 ./assets/*.js, 任何协议都能解析.
  base: '',
  plugins: [svelte()],
  clearScreen: false,
  build: {
    // 12-01 安全审计 (显式化, 不靠默认值):
    //   - 不产 sourcemap: 前端源码映射会把业务逻辑(接口路径/内部字段)原样带给客户
    //   - 去掉 console/debugger: 正式包不打调试输出, 防日志泄露与调试器断点改状态
    sourcemap: false,
    minify: "esbuild",
    esbuild: { drop: ["console", "debugger"] },
  },
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? { protocol: "ws", host, port: 1421 }
      : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
}));
