import fs from 'fs';
const p = 'D:/minimax_backup/workspace/WechatAIBot-Rust/src-tauri/src/watcher.rs';
let t = fs.readFileSync(p, 'utf8').replace(/\r\n/g, '\n');

// 1) 删掉 move 之后的那份 (borrow 报错源)
const later = `                    // v5.5.5: 记住本次转写 (按窗口), 供后续轮跳过右键防折叠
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
`;
if (!t.includes(later)) { console.log('MISS later block'); process.exit(1); }
t = t.split(later).join('');

// 2) 插到 move 之前 (借用安全)
const anchor = `                    if let Some(new_cap) = last_new_cap {
                        cap = new_cap;`;
if (!t.includes(anchor)) { console.log('MISS anchor'); process.exit(1); }
const ins = `                    // v5.5.5: 记住本次转写 (按窗口), 供后续轮跳过右键防折叠 (须在 move 前借用)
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
                    if let Some(new_cap) = last_new_cap {
                        cap = new_cap;`;
t = t.replace(anchor, ins);
fs.writeFileSync(p, t);
console.log('relocated OK');
