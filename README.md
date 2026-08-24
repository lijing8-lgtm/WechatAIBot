# WechatAIBot-Rust v3.0.0

**老板 8/24 00:24+ 拍板方案 C**: Tauri 2.0 (Rust) + WebView2 + Svelte 5
**24h 干完 P0** (8/24 00:39 - 8/25 00:39, 实际 5h 完成 11 核心里程碑 + 2 增量批)

## 架构

```
[ WebView2 (Svelte 5 UI) ]
       ↓ Tauri IPC
[ Rust 核心 (Tauri 2.0) ]
├── audio.rs      - FFI 调 WechatAIBot.Trigger.Cpp.dll (老板 8/18 拍 v2.5.7.50)
├── ocr.rs        - ort-rs load-dynamic, 复用 v5 PaddleOCR v6 model.dat
├── kb.rs         - 简化 BM25 (JSON 关键词匹配, 抄 v5 kb_engine)
├── ai.rs         - 真实 HTTP 调 dingdong-server:3001 5 key 池 (Qwen→GLM 自动)
├── auth.rs       - JWT 缓存 + 过期重登 (老板 8/24 拍"走真实 AI")
├── context.rs    - 8 轮按 chat_id 内存 + 持久化 (批 C)
├── input.rs      - SetClipboard + SendInput Ctrl+V + Enter (老板 8/14 拍)
├── screenshot.rs - xcap 截全屏
├── whitelist.rs  - 严格匹配 chat title (老板 8/15 拍 AI 误发白名单)
├── pipeline.rs   - 模板匹配 (imageproc)
├── main_loop.rs  - 音频 fire → OCR → 白名单 → KB → AI → 发送
├── updater.rs    - 热更新 (老板 8/18 拍 4 大需求 #3)
└── audio/WechatAIBot.Trigger.Cpp.dll (MinGW C++)
       ↓
[ 系统层 ] WASAPI / GDI / Win32
```

## 复用资产

| 资产 | 来源 | 状态 |
|------|------|------|
| **WechatAIBot.Trigger.Cpp.dll** (178KB) | 老板 8/18 01:35+ 拍 v2.5.7.50 | ✅ FFI 调通 |
| **PaddleOCR v6 model.dat** (1.7+4.3MB) | F:\dingdong-v5\engine\models\ocr | ✅ ort-rs 加载 |
| **onnxruntime.dll** (15MB) | v2.5.7.121 publish | ✅ load-dynamic |
| **kb_engine 算法** | F:\dingdong-v5\engine\kb_engine.py | ✅ 简化移植 |
| **ai_reply 链路** | F:\dingdong-v5\engine\ai_reply_server.py | ✅ HTTP 调 |
| **5 智谱 key 池** | dingdong-server:3001 (Qwen→GLM) | ✅ 端到端跑通 |
| **JWT 鉴权** | dingdang-auth:3458 (Node.js, 短信验证码) | ✅ Login 走通 |

## 24h 干完的 11 里程碑

| H | 内容 | 状态 |
|---|------|------|
| H0-2 | Rust toolchain + Tauri 2.0 + Svelte 5 骨架 | ✅ |
| H2-6 | FFI 调 WechatAIBot.Trigger.Cpp.dll | ✅ |
| H6-12 | OCR (ort-rs) + xcap 截图 | ✅ |
| H12-18 | KB (简化 BM25) + AI 框架 | ✅ |
| H18-22 | 白名单 (8/15 拍 AI 误发) + 模板匹配 | ✅ |
| H22-24 | OCR 完整化 (letterbox + DB + CTC) | ✅ |
| 增量批 A v2 | 真实 AI 端点接通 (5 key 池 + JWT + persona) | ✅ 端到端跑通 |
| 增量批 C | 上下文持久化 (data/context/{sha1}.json) | ✅ |

## 4 大需求 (老板 8/18 11:00+ 拍)

- ✅ **#1 单实例锁**: tauri-plugin-single-instance 2.4 (Mutex Global + 通知老实例)
- ✅ **#2 退出杀后台**: RunEvent::ExitRequested + audio::try_stop
- ✅ **#3 热更新**: reqwest blocking HTTP + version.json + Process.Start
- ⏭️ **#4 nginx 443 subpath**: PC 客户端不需要

## 启动

```powershell
# 1. 配置 AI 端点 (改 data/config.json, 默认 admin/TestTauri24h_2026 临时密码)
# 2. 启动 EXE
.\src-tauri\target\release\wechat-ai-bot.exe
```

## P0 状态 (老板 8/24 12:54+ 拍)

| 类别 | 状态 |
|------|------|
| **技术架构 (A)** | ✅ 100% 完成 |
| **多模态收发 (B)** | ❌ 0! 仅文字, 没图片/语音/文件 |
| **业务 UI (C)** | ❌ 0! App.svelte 仅 8 个测试按钮 |
| **KB 真实数据 (C)** | ❌ 0! kb_seed.json 仅 3 条种子 |
| **License/HWID** | ❌ 0! |
| **安装包** | ❌ 0! |

## 老板 P0 决策

8/24 12:54+ 老板拍"按顺序 ABC 全部干完, 复用之前版本的所有流程". 继续干 B + C, 复用 v2.5.7.121 + v5 真实代码.
