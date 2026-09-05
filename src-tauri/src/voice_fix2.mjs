import fs from 'fs';
const p = 'D:/minimax_backup/workspace/WechatAIBot-Rust/src-tauri/src/watcher.rs';
let t = fs.readFileSync(p, 'utf8').replace(/\r\n/g, '\n');
const a = `                    if let Some(new_blocks) = last_new_blocks {
                        blocks = new_blocks;
                    }
                }
            } else {`;
const b = `                    if let Some(new_blocks) = last_new_blocks {
                        blocks = new_blocks;
                    }
                    // v5.5.5: 记住本次转写 (按窗口), 供后续轮跳过右键防折叠
                    if has_new_text {
                        if let Some(nb) = &last_new_blocks {
                            let new_texts: Vec<String> = nb.iter()
                                .map(|bb| bb.text.trim().to_string())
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
            } else {`;
if (!t.includes(a)) { console.log('MISS'); process.exit(1); }
t = t.split(a).join(b);
fs.writeFileSync(p, t);
console.log('tail patch OK');
