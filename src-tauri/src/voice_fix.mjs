import fs from 'fs';
const p = 'D:/minimax_backup/workspace/WechatAIBot-Rust/src-tauri/src/watcher.rs';
let t = fs.readFileSync(p, 'utf8').replace(/\r\n/g, '\n');
let n = 0;
function rep(a, b) {
  if (!t.includes(a)) { console.log('MISS: ' + JSON.stringify(a.slice(0, 80))); process.exitCode = 1; return; }
  t = t.split(a).join(b);
  n++;
}

rep(`    /// 上次错误
    pub last_error: Mutex<String>,
}`,
`    /// 上次错误
    pub last_error: Mutex<String>,
    /// v5.5.5: 本窗口已转换过的语音转写文本 (最近 5 条) —
    ///   防止对"已转文字"的语音再次右键 (菜单第一项变"收起文字"→折叠→整轮中止→后面文字消息连坐)
    voice_done: Mutex<std::collections::HashMap<i64, Vec<String>>>,
}`);

rep(`            last_error: Mutex::new(String::new()),
        }
    }`,
`            last_error: Mutex::new(String::new()),
            voice_done: Mutex::new(std::collections::HashMap::new()),
        }
    }`);

rep(`                // 老板 8/28 07:12+ E2: 语音转换中 (chat 此刻还没拿到, 先空)
                STATUS.publish(BotStage::VoiceConverting, "", "正在转换语音消息...");
                if let Err(e) = crate::input::convert_voice_to_text(screen_x, screen_y) {`,
`                // v5.5.5 (老板 9/5 反馈 "语音转文字点两次, 第二次把文字折叠, 后面文字也不回复"):
                //   已转文字的语音气泡, 右键菜单第一项变成"收起文字" → 再点=折叠
                //   → 2 次 OCR 无新文字 → 旧逻辑整轮中止 → 语音后面的文字消息全连坐不回复。
                //   修: 按窗口记住已转换过的转写文本; 转写仍在展开态 (当前 blocks 能匹配到) → 跳过右键,
                //   直接带着当前 blocks 走步骤 5 (后面的文字消息正常被提取回复)。
                let already_done: Vec<String> = WATCHER.voice_done.lock().unwrap()
                    .get(&(hwnd.0 as i64)).cloned().unwrap_or_default();
                let transcription_expanded = !already_done.is_empty() && blocks.iter().any(|b| {
                    let bt = b.text.trim();
                    bt.chars().count() >= 6
                        && already_done.iter().any(|p| {
                            let pt = p.trim();
                            pt.chars().count() >= 6 && (pt.contains(bt) || bt.contains(pt))
                        })
                });
                if transcription_expanded {
                    crate::runtime_log::warn("[watcher] 步骤4.5: 该语音的转写已在展开态, 跳过右键 (防折叠), 直接用当前画面文字走流程");
                } else {
                // 老板 8/28 07:12+ E2: 语音转换中 (chat 此刻还没拿到, 先空)
                STATUS.publish(BotStage::VoiceConverting, "", "正在转换语音消息...");
                if let Err(e) = crate::input::convert_voice_to_text(screen_x, screen_y) {`);

rep(`                    if let Some(new_blocks) = last_new_blocks {
                        blocks = new_blocks;
                    }
                }
            }
        } else {`,
`                    if let Some(new_blocks) = last_new_blocks {
                        blocks = new_blocks;
                    }
                    // v5.5.5: 记住本次转写 (按窗口), 供后续轮跳过右键防折叠
                    if has_new_text {
                        if let Some(nb) = &last_new_blocks {
                            let new_texts: Vec<String> = nb.iter()
                                .map(|b| b.text.trim().to_string())
                                .filter(|s| s.chars().count() >= 6)
                                .filter(|s| !old_block_texts.contains(s))
                                .collect();
                            if let Some(best) = new_texts.iter().max_by_key(|s| s.chars().count()) {
                                let mut done = WATCHER.voice_done.lock().unwrap();
                                let e = done.entry(hwnd.0 as i64).or_default();
                                if !e.contains(best) {
                                    e.push(best.clone());
                                    if e.len() > 5 {
                                        let rm = e.len() - 5;
                                        e.drain(0..rm);
                                    }
                                }
                            }
                        }
                    }
                }
                }
            }
        } else {`);

fs.writeFileSync(p, t);
console.log('voice fix applied: ' + n + '/4 edits');
