# 语音复刻引擎选型报告 (2026-09-16)

> 背景: 老板实测阿里百炼 `cosyvoice-v3.5-flash` 与 `v3.5-plus` 两个档位，
> 结论均为「像本人但 AI 味太重」，判定百炼云端路线不够用，要求调研市场最优方案。

---

## 01 · 核心结论

**中文音色相似度第一 = `Fun-CosyVoice3-0.5B`（阿里 Qwen 开源版），且是 Apache-2.0 可商用许可。**

关键洞察: **百炼云端版 ≠ 开源版**。
老板试的是百炼商业化封装（可能是压缩档或参数受限档），
而论文与官方 README 里拿到中文相似度第一的是**开源自部署版**。

---

## 02 · 硬证据: 两份官方论文数据相互印证

### 表 A — IndexTTS 官方 README (CV3-Eval, 零样本克隆)

| 模型 | 参数量 | 中文 WER↓ | **中文 SS↑(相似度)** |
|---|---|---|---|
| **CosyVoice3-0.5B** | 0.5B | 3.84 | **80.01** 🥇 |
| IndexTTS2.5-RL | 0.8B | 3.93 | 77.92 |
| IndexTTS2.5 | 0.8B | 4.36 | 77.10 |
| VoxCPM2 | 2B | 3.88 | 74.99 |
| Qwen3-TTS | 1.7B | 3.27 | 73.02 |
| OmniVoice | 0.8B | 3.41 | 72.99 |
| Moss-TTS 1.5 | 8B | 4.02 | 72.68 |
| FireRedTTS-2 | 1.5B | 8.22 | 68.10 |
| Fish Audio S2 Pro | 4B | 3.62 | 67.79 |

### 表 B — CosyVoice 官方 README (自有测试集)

| 模型 | 开源 | 参数量 | test-zh CER↓ | **test-zh SS↑** |
|---|---|---|---|---|
| **Fun-CosyVoice3-0.5B-2512** | ✅ | 0.5B | 1.21 | **78.0** |
| Fun-CosyVoice3-0.5B-2512_RL | ✅ | 0.5B | 0.81 | 77.4 |

> 两张表都是**模型方自己论文/README 公布的官方数据**，互相独立、结论一致：
> CosyVoice3 系列在中文音色相似度上领先。

### 补充: CosyVoice 官方自述
> "surpassing its predecessor (CosyVoice 2.0) in **content consistency, speaker similarity, and prosody naturalness**"
> "Achieves **state-of-the-art** performance in content consistency, speaker similarity, and **prosody naturalness**"

**prosody naturalness（韵律自然度）= 正是老板感觉"AI 味重"的那个维度。**

---

## 03 · 候选方案对比

| 方案 | 中文相似度 | 许可 | 部署 | 成本 | 判定 |
|---|---|---|---|---|---|
| **Fun-CosyVoice3-0.5B** | **78~80 (第一)** | **Apache-2.0 ✅可商用** | 自部署 (GPU) | 一次性 GPU | ⭐ **首选** |
| 百炼云端 CosyVoice | 未知(商业化档) | 云服务 | 调 API | 0.8-1.5元/万字符 | 实测 AI 味重，弃 |
| IndexTTS2.5 | 77.1~77.9 | 见仓库 | 自部署 | 一次性 GPU | 备选 |
| Fish Audio S2 Pro | 67.79 | **研究许可 ⚠ 不可商用** | 自部署/云 | — | **排除(法务)** |
| GPT-SoVITS | — | MIT ✅ | 自部署 | — | 需较长素材(10分钟级) |
| MiniMax / 火山 | 未验证 | 云服务 | 调 API | 未验证 | 待验证 |

### ⚠ 已排除: fish-speech
其许可为 **FISH AUDIO RESEARCH LICENSE**（非开源），README 明确写
"we will take action against any violation" —— **商业软件不可用**。

---

## 04 · 落地路径

### 路线 A: 自部署 Fun-CosyVoice3 (推荐)
```
本机/客户机 GPU 跑 CosyVoice3-0.5B
  → 录音 10 秒 → 本地复刻 → 本地合成 → 写进虚拟声卡 → 微信发送
```
**优点**
- 中文相似度最高（78~80）
- Apache-2.0 可商用，无授权风险
- **零 API 成本、无 3 RPS 限流、无 1000 音色配额**
- 离线可用，客户隐私数据不出本机
- 无云端合规传输出问题

**缺点**
- 客户机需 GPU（显存要求待实测，0.5B 模型估计 2-4GB）
- 首次需下载模型（1-2GB）
- 需处理 CUDA 依赖分发

### 路线 B: 云端自部署 CosyVoice3
在 ECS 上部署 → ⚠ **不可行**：ECS 仅 2核/3.4GB 且**无 GPU**。

### 路线 C: 需 GPU 云服务器
租 GPU 实例跑 CosyVoice3 → 成本高（月租千元级），且仍有限流/合规问题。

---

## 05 · 待验证 (建议下一步实测)

1. **CosyVoice3 在无 GPU 机器上的表现** —— 0.5B 模型 CPU 推理能否达到可用速度？
   （若能，则客户机无显卡也能用，价值巨大）
2. **最低显存要求** —— 官方 README 未给明确数字，需实测
3. **10 秒素材的实际复刻效果** —— 论文数据是测试集，真实客服句子需实测
4. MiniMax / 火山的音质档次（若自部署路线受阻，作为云端备选）
5. 本机是否有可用 GPU（决定能否立刻试）

---

## 06 · 与微信链路的配合

微信语音消息是**低码率压缩编码**（厂商常用 SILK，约 6-24kbps）。
这意味着:
- ✅ 有利面: 压缩会抹掉部分高频细节，**可能掩盖 TTS 的细微瑕疵**
- ⚠️ 不利面: 也可能放大某些失真

**建议**: 复刻效果好坏的最终判断，必须**以"微信里听到的"为准**，
而不是以本地播放的 wav 为准 —— 两者可能明显不同。

---

## 07 · 附: 官方链接

- CosyVoice 仓库 (Apache-2.0) https://github.com/QwenAudio/CosyVoice
- Fun-CosyVoice3-0.5B 模型 https://www.modelscope.cn/models/FunAudioLLM/Fun-CosyVoice3-0.5B-2512
- CosyVoice3 论文 https://arxiv.org/pdf/2505.17589
- CV3-Eval 测试集 https://github.com/FunAudioLLM/CV3-Eval
- IndexTTS (含对比表) https://github.com/index-tts/index-tts
- fish-speech (许可受限) https://github.com/fishaudio/fish-speech
