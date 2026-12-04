// 批 A v4: AI 端点切到 6000 wechatbot-ai (老板 8/25 21:01+ 拍)
// 老板 8/25 20:58+ wechatbot-ai v1.1.0 上线 (5 key 池轮询 + cooldown 30s, Desktop/glm-4.txt)
// 路径: POST https://dingdang.asia/ai-proxy/v1/chat/completions
//   鉴权: Authorization: Bearer <wechatbot-auth JWT>(HS256, 24h)
//   请求: {model, messages, max_tokens}  (OpenAI 兼容)
//   响应: {choices:[{message:{content:"..."}},...]}  (OpenAI 兼容)
// 后端: 6 dashscope key 池 round-robin, 失败/429 切下一个 cooldown 30s
//   A31(老板 9/4 拍板): 多模态自动 — body 含 image_url → qwen3.7-flash 原生多模态, 纯文本 → qwen3.7-flash
//   (服务端 wechatbot-ai 统一选 model; 客户端零 model 字段, 见 server.js UPSTREAM_MODEL)
// 鉴权: 客户端零 key (老板 8/18 13:33+ 拍) — license 走 JwtAddon 6001 (license_key + hwid → JWT), 但 ai_call 端点本身不要 JWT
// 错误 fallback: 网络/超时/限流 → 返 KB answer 或本地默认 (不抛)
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Serialize)]
pub struct AiRequest {
    pub query: String,
    pub kb_answer: Option<String>,
    pub persona: String,
    pub chat_id: String,
    pub reply_style: String,
    pub ai_name: String,
    /// A11-A(老板 9/2 17:15 拍板 "看图直答"): 气泡 PNG 的 base64, 空 = 纯文本.
    /// build_messages 据此把最后一条 user 转成 content 数组 (image_url, OpenAI 兼容多模态).
    pub images: Vec<String>,
    /// 9/20 老板拍板(上下文瘦身): 写进 CONTEXT 历史时代表"用户"那一条的文本。
    ///   None = 沿用 query (辅助调用: 改写/建议/事实卡等, query 本身就是客户原话或短指令)。
    ///   主回复链必须传 Some(原始客户消息) —— query 是 build_prompt_v2 产出的**整段 user prompt**
    ///   (KB 块 + RAG 教材 + 时间/快递块), 存进历史会让这些内容在后续 10 轮里被反复重发:
    ///   体积膨胀 10 倍以上 (与 context.rs:12 "10 轮≈240 字"的设计假设严重不符),
    ///   且上一轮检索到的教材被当成"客户说过的话"回灌 (语义污染)。
    pub context_user_text: Option<String>,
}

/// Phase D: AI 回复 + 要发送的文件/图片列表
#[derive(Clone, Debug, Default, Serialize)]
pub struct AiReply {
    pub text: String,
    /// 相对 data/ 的路径, 如 "data/media/images/foo.png"
    pub media_refs: Vec<String>,
    /// A30(老板 9/3 拍板): true = 本轮文本是兜底/降级产物 (未激活 fallback、
    ///   biz error、空 content 的 rot_pick 短句) — 不是真实生成结果,
    ///   禁止写入语义缓存 (防兜底文案被 7 天直返复读)
    pub degraded: bool,
}

/// 解析 AI 回复中的 [SEND_FILE:path] / [SEND_IMAGE:path] 标记, 从文本剥离
/// 返回 (干净文本, media_refs)
/// 老板 8/27 17:14+ P0: watcher 发送链路调用 (素材发送之前无人执行, 素材功能瘫痪根因)
/// 老板 9/9 拍板: 标记可与正文同行。实测 LLM 输出 "发张自拍哈 [SEND_IMAGE:...]" 这种内联形态,
///   旧版只认独立成行的标记 → 标记没剥离、原样发给客户, 素材一个也没发出去
///   (老板原话: "你发的图片, 文件, 全部就是这样一串, 根本没有真正发过去")
pub fn extract_media_refs(reply: &str) -> (String, Vec<String>) {
    let mut refs = Vec::new();
    let mut clean = String::with_capacity(reply.len());
    let mut rest = reply;
    while let Some(start) = rest.find('[') {
        let tail = &rest[start..];
        let after = tail
            .strip_prefix("[SEND_FILE:")
            .or_else(|| tail.strip_prefix("[SEND_IMAGE:"));
        match after.and_then(|a| a.find(']').map(|end| (&a[..end], &a[end + 1..]))) {
            Some((path, remain)) if !path.trim().is_empty() => {
                refs.push(path.trim().to_string());
                clean.push_str(&rest[..start]);
                rest = remain;
            }
            // 空路径 / 无闭合括号 → 不是标记, 原样保留, 不吞正文
            _ => {
                let ch = rest[start..].chars().next().unwrap_or('[');
                clean.push_str(&rest[..start + ch.len_utf8()]);
                rest = &rest[start + ch.len_utf8()..];
            }
        }
    }
    clean.push_str(rest);
    // 标记独占一行时剥离后会留下空行/行尾空格, 收干净
    let text = clean
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    (text.trim().to_string(), refs)
}

#[derive(Clone, Debug, Deserialize)]
struct OpenAiChoice {
    message: Option<OpenAiMessage>,
}
#[derive(Clone, Debug, Deserialize)]
struct OpenAiMessage {
    content: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
struct OpenAiUsage {
    #[serde(default)]
    prompt_tokens: u64,
    #[serde(default)]
    completion_tokens: u64,
}
#[derive(Clone, Debug, Deserialize)]
struct OpenAiResp {
    choices: Option<Vec<OpenAiChoice>>,
    #[serde(default)]
    error: Option<serde_json::Value>,
    // A30-6 完整版: 云端 server.js 透传上游 usage (老板 9/3 拍板 A)
    #[serde(default)]
    usage: Option<OpenAiUsage>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PersonaPreset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub scene: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub description: String,
    pub system_prompt: String,
    // v3.1 老板 8/28 拍"完整全部执行并检验": 区分内置 vs 用户自定义
    #[serde(default)]
    pub is_builtin: bool,
    // v5.6.0 (9/6 老板反馈): 对话示例段 (3 条精选 Q+A + scene tag), 用于"看人设"弹层
    #[serde(default)]
    pub examples: Vec<crate::kb_pack::PersonaExample>,
    // ===== v5.6.0 (9/6 老板拍板): 人设真实身份 4 字段 (拟人化答疑一致性) =====
    // 用户在人设编辑器填, 调 LLM 时动态拼进系统提示词 (不落盘 system_prompt, 改填即生效)
    #[serde(default)]
    pub nickname: String,   // 对外称呼 (姓/名/店称呼, 如 "李婷" "小王" "婷姐"); 空=不透露
    #[serde(default)]
    pub gender: String,     // "女" / "男" / ""(不透露)
    #[serde(default)]
    pub birthday: String,   // "1995-03-15" 或 "3月15日"; 空=不透露
    #[serde(default)]
    pub hometown: String,   // 籍贯 "四川成都"; 空=不透露
}

/// v5.6.0 (9/6 老板拍板): 身份 4 字段 → 系统提示词注入块.
/// 全空 → 返回空串 (老数据零行为变化, 不注入).
/// 有填 → 注入"真实身份"块: 按设定答, 严禁编造, 没填的项被问到说"回头给您确认", 不主动推销隐私.
pub fn identity_block(p: &PersonaPreset) -> String {    let nickname = p.nickname.trim();
    let gender = p.gender.trim();
    let birthday = p.birthday.trim();
    let hometown = p.hometown.trim();
    if nickname.is_empty() && gender.is_empty() && birthday.is_empty() && hometown.is_empty() {
        return String::new();
    }
    let mut facts: Vec<String> = Vec::new();
    if !nickname.is_empty() { facts.push(format!("姓名/称呼：{}", nickname)); }
    if !gender.is_empty() { facts.push(format!("性别：{}", gender)); }
    if !birthday.is_empty() { facts.push(format!("生日：{}", birthday)); }
    if !hometown.is_empty() { facts.push(format!("籍贯：{}", hometown)); }
    let mut unfilled: Vec<&str> = Vec::new();
    if nickname.is_empty() { unfilled.push("姓名"); }
    if gender.is_empty() { unfilled.push("性别"); }
    if birthday.is_empty() { unfilled.push("生日"); }
    if hometown.is_empty() { unfilled.push("籍贯"); }
    let mut s = String::from("\n\n## 你的真实身份（用户设定的个人信息，聊天中涉及你个人的问题一律以此为准）\n");
    s.push_str(&facts.join("\n"));
    // v5.9.27: 与 9/22 "岔开话题" 裁决对齐 (旧句"你是老板本人/亲自回消息"是承认式解释, 已废);
    //   与 brain.js identityBlock 逐字节同步
    s.push_str("\n- 对方问你是不是机器人：别承认也别解释，一句带过把话头引回正事，不提 AI。\n");
    s.push_str("- 涉及上面信息的问题按此答，一字不差；没设定");
    if !unfilled.is_empty() {
        s.push_str(&format!("（{}）", unfilled.join("、")));
    }
    s.push_str("的内容，一律说“这个我回头确认下”，严禁编造，也别说“没填/不想说”。\n");
    s.push_str("- 对方没问你的个人信息，不主动交代。\n");
    s
}

/// v5.6.0 (9/6 老板拍板): 当前 active 人设的身份块 (pipeline 白名单定制语气路径用 —
/// 联系人级 persona 只改语气/关系, "我是谁"(姓名/性别/生日/籍贯)仍按全局人设答)
pub fn identity_block_of_active() -> String {
    let p = AI_CLIENT.active_persona();
    identity_block(&p)
}

/// 2026-12-03: 人设自带的对话示例真正进提示词 (此前 examples 只用于界面"看人设"弹层,
///   LLM 完全看不到 —— 小模型学语气靠示范远强于靠条文)。
///   空 → 返回空串 (老数据零行为变化); 最多 3 条, 单条截 80 字防长例子挤占 token。
///   ⚠ 与云端 brain.js personaExamples 逐字节同款格式, 改一边必须同步另一边。
pub fn persona_examples_block(examples: &[crate::kb_pack::PersonaExample]) -> String {
    let items: Vec<&crate::kb_pack::PersonaExample> = examples
        .iter()
        .filter(|e| !e.q.trim().is_empty() && !e.a.trim().is_empty())
        .take(3)
        .collect();
    if items.is_empty() {
        return String::new();
    }
    let mut s = String::from("\n\n## 说话示例 (学这个语气和长度, 别照抄原话)\n");
    for e in items {
        let q: String = e.q.trim().chars().take(40).collect();
        let a: String = e.a.trim().chars().take(80).collect();
        s.push_str(&format!("对方：{}\n你：{}\n", q, a));
    }
    s
}

/// 2026-12-03: 上一条我方回复是否以问句结尾 (连续反问冷却用)。
///   真人不会每轮都用问号收尾勾着对方; 小模型一旦形成"反问收尾"惯性, 客户会明显感觉是机器。
///   只看该会话 CONTEXT 里最后一条 assistant, 空文本/无记录一律 false。
pub fn last_reply_asked(chat_id: &str) -> bool {
    if chat_id.trim().is_empty() {
        return false;
    }
    let msgs = crate::context::CONTEXT.get(chat_id);
    msgs.iter()
        .rev()
        .find(|m| m.role == "assistant")
        .map(|m| {
            let t = m.content.trim_end();
            t.ends_with('?') || t.ends_with('？')
        })
        .unwrap_or(false)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PersonaStore {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub active: String,
    #[serde(default)]
    pub presets: Vec<PersonaPreset>,
}

impl PersonaStore {
    pub fn load() -> Self {
        let path = crate::screenshot::data_path("persona.json");
        match std::fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }
    pub fn get_active(&self) -> Option<&PersonaPreset> {
        self.presets.iter().find(|p| p.id == self.active)
    }
    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    pub fn get_by_id(&self, id: &str) -> Option<&PersonaPreset> {
        self.presets.iter().find(|p| p.id == id)
    }
    /// P11 (老板 8/30 16:14 拍板 B): 拿当前 active 预设的 system_prompt 文本
    /// 用于白名单条目 persona 字段为空时兜底, 给 LLM 完整约束
    pub fn get_active_system_prompt(&self) -> Option<String> {
        // v5.6.0 (9/6 老板拍板): 身份 4 字段 (姓名/性别/生日/籍贯) 动态拼入, 不落盘 system_prompt
        // 2026-12-03: 人设自带的对话示例一并拼入 (学语气)
        self.get_active().map(|p| {
            p.system_prompt.clone() + &identity_block(p) + &persona_examples_block(&p.examples)
        })
    }
}

#[derive(Default)]
struct AiState {
    personas: Option<PersonaStore>,
}

#[derive(Clone)]
pub struct AiClient {
    state: Arc<Mutex<AiState>>,
    // v5.8.8 (9/13 审计 P2): 由裸 Client 改为 Option —— 构造失败不再 `.expect()` 打死整个进程。
    //   release 是 panic="abort", 一次 TLS 后端初始化失败 = 软件瞬间消失且无弹窗;
    //   而这里的 None 只会让这一轮 AI 调用返回 Err, 主链路本来就有 mock 兜底可走。
    http: Option<reqwest::blocking::Client>,
    /// A31(9/4): 结构化提取类长请求 (reply_style="json": fact_card 抽卡 / kb_summarize) 专用,
    ///   实测密集 15 行价目关思考后 ≈15s, 90s 留足余量; 普通微信回复保持 30s 快速失败+重试不变
    http_slow: Option<reqwest::blocking::Client>,
}

impl AiClient {
    pub fn new() -> Self {
        // v5.31 P1-1 修复: 分离 connect_timeout (10s) + 总 timeout (30s)
        //   旧版只设总 timeout, 慢网络下 connect 阶段可能耗 60s+ (reqwest 默认)
        //   connect 失败应立即重试 (不是拖 30s 才放弃)
        // v5.8.8 (9/13 审计 P2): 原来是 `.expect("ai http client build")` ——
        //   在 `panic = "abort"` 下这就是"TLS 后端初始化失败 → 整个软件瞬间消失且无弹窗"。
        //   现在构造失败只记 ERROR 并存 None, 该轮调用返回 Err (主链路有 mock 兜底),
        //   软件照常运行、其它功能不受影响。
        let build = |connect: u64, total: u64, label: &'static str| {
            match crate::net::client_builder()
                .connect_timeout(Duration::from_secs(connect))
                .timeout(Duration::from_secs(total))
                .build()
            {
                Ok(c) => Some(c),
                Err(e) => {
                    crate::runtime_log::err(&format!(
                        "[ai] {} HTTP 客户端构造失败 ({}), 该通道不可用 (软件继续运行)",
                        label, e
                    ));
                    None
                }
            }
        };
        let http = build(10, 30, "普通回复");
        let http_slow = build(10, 90, "结构化提取");
        Self { state: Arc::new(Mutex::new(AiState::default())), http, http_slow }
    }

    pub fn load_personas(&self) {
        let p = PersonaStore::load();
        let mut s = self.state.lock();
        s.personas = Some(p);
    }

    /// v5.6.1 (老板 9/7 "基础人设是空的"): 出厂人设迁移。
    ///   NSIS 升级对 persona.json 是 "改名备份→装新→还原旧文件" (installer.nsi 79-80/108-110),
    ///   老装机位的 persona.json 永远停在出厂旧版: 新增 preset (weike_generic/microai_sales) 根本不存在,
    ///   通用基础方案指向几十字的空壳副本 (pack_state.generic_persona=user_mtq1ynd8, 45 字)。
    ///   启动时把出厂 preset (编译期内嵌 data/persona.json) 合并进本地:
    ///   - 本地缺这个 id → 追加
    ///   - 本地有但 system_prompt < 100 字 (空壳) → 用出厂版覆盖
    ///   用户自定义 preset 一律不动; active 不改。
    ///   随后修 pack_state.json: generic_persona 指向不存在的 id 或空壳 → 回 weike_generic。
    pub fn persona_migrate_v561() {
        // v5.9.19 大脑上云 (老板 9/20 拍板 "1,2,3都上云"): 旧 include_str 出厂人设内嵌**移除** —
        //   编译期常量等于把出厂预设种进二进制, 与"语料不进包"矛盾。内置预设的升级通道改为
        //   云端语料下发 (cloud_brain::apply_corpus → kb_pack::upsert_persona_if_changed)。
        //   本函数保留: 废弃预设清理 + pack_state.generic_persona 弱引用修补。
        let mut store = PersonaStore::load();
        let mut changed = 0usize;
        // v5.9.19: 出厂预设整批覆盖分支已随 include_str 一起移除 (云端语料负责内置预设内容)
        // v5.6.5 (老板 9/7 反馈"还是老的"铁证):
        //   DEPRECATED 名单不全, 老板机的 persona.json 仍残留老 preset:
        //   - tech_support / designer / office_clerk (v5.6.0 5 builtin 里的 3 个, v5.6.2 commit 81091ad 删了但没加进清理名单)
        //   - pack_custom (industry_custom.json 套包的 sync_persona 写入, v5.6.2 commit 81091ad 删 industry_custom.json 但 persona.json 里的 pack_custom preset 永不被清)
        //   老 prompt 还在 → AI 还在用旧 system_prompt → 老板看着"根本没修复"
        //   扩展为 13 项: 7 老精简 + 4 v5.6.2 删的出厂 builtin/人设 + 2 个微客AI销售预设 (2026-12-03 下线)
        const DEPRECATED: [&str; 13] = [
            // v5.6.0 → v5.6.1 精简 (9/6 拍板 11→5 builtin, 9/7 v5.6.2 又删 3 个 builtin, 9/6 weike_generic 并入 base_common)
            "weike_ai",
            "sales_assistant",
            "sales_manager",
            "auto_sales",
            "slim_ecommerce",
            "slim_onsite",
            "weike_generic",
            // v5.6.2 (9/7 commit 81091ad) 删的 3 个 builtin
            "tech_support",
            "designer",
            "office_clerk",
            // v5.6.2 (9/7 commit 81091ad) 删 industry_custom.json 时未清理的 sync_persona 残留
            "pack_custom",
            // 2026-12-03 老板令「微客AI·销售方案不要了」: 套包下线, 镜像人设/旧销售预设一并清
            "microai_sales",
            "pack_weikeai",
        ];
        let active_id = store.active.clone();
        let before = store.presets.len();
        store.presets.retain(|p| {
            let keep = !(DEPRECATED.contains(&p.id.as_str()) && p.id != active_id);
            if !keep {
                changed += 1;
            }
            keep
        });
        if store.presets.len() != before {
            crate::runtime_log::info(&format!(
                "[persona] 迁移清理已废弃出厂预设 {} 个 ({} → {})",
                before - store.presets.len(),
                before,
                store.presets.len()
            ));
        }
        let weak = |id: &str| {
            store
                .presets
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.system_prompt.chars().count() < 100)
                .unwrap_or(true)
        };
        let gs_path = crate::screenshot::data_path("pack_state.json");
        if let Ok(txt) = std::fs::read_to_string(&gs_path) {
            if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&txt) {
                let gp = v
                    .get("generic_persona")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                if gp.is_empty() || weak(&gp) {
                    // v5.6.1: weike_generic preset 已删, 通用接待并到 base_common (pack_common)
                    v["generic_persona"] = serde_json::json!("pack_common");
                    if let Ok(s) = serde_json::to_string_pretty(&v) {
                        if std::fs::write(&gs_path, s).is_ok() {
                            changed += 1;
                        }
                    }
                }
            }
        }
        if changed > 0 {
            let path = crate::screenshot::data_path("persona.json");
            if let Ok(s) = serde_json::to_string_pretty(&store) {
                let _ = std::fs::write(&path, s);
            }
            crate::runtime_log::info(&format!("[persona] v5.6.1 出厂预设迁移完成 ({} 处修补)", changed));
        }
    }

    pub fn list_presets(&self) -> Vec<PersonaPreset> {
        let s = self.state.lock();
        s.personas.as_ref().map(|p| p.presets.clone()).unwrap_or_default()
    }

    pub fn active_persona(&self) -> PersonaPreset {
        let s = self.state.lock();
        s.personas.as_ref()
            .and_then(|p| p.get_active().cloned())
            .unwrap_or_else(|| PersonaPreset {
                id: "default".into(),
                name: "默认客服".into(),
                scene: "客服".into(),
                icon: "message-circle".into(),
                description: "fallback".into(),
                // A26(老板 9/3 拍板 A+B) 补: 去"AI 客服"自称 + 与全局禁 emoji 对齐
                system_prompt: "你是店里的接待, 帮老板看微信, 短句口语, 不发 emoji。".into(),
                is_builtin: true,
                examples: vec![],
                // v5.6.0 (9/6): 身份 4 字段走 Default (空=不注入)
                ..Default::default()
            })
    }

    pub fn set_active(&self, id: &str) {
        let mut s = self.state.lock();
        if let Some(p) = s.personas.as_mut() {
            p.active = id.to_string();
            let path = crate::screenshot::data_path("persona.json");
            if let Ok(s_json) = serde_json::to_string_pretty(p) {
                let _ = std::fs::write(path, s_json);
            }
        }
    }

    // v3.1 老板 8/28 拍"完整全部执行并检验": 用户自定义人设 CRUD
    pub fn save_custom_persona(&self, preset: PersonaPreset) -> Result<PersonaPreset, String> {
        let mut s = self.state.lock();
        let store = s.personas.as_mut().ok_or("personas not loaded")?;
        // 不允许覆写内置
        let new_preset = PersonaPreset {
            is_builtin: false,
            ..preset
        };
        if let Some(existing) = store.presets.iter_mut().find(|p| p.id == new_preset.id) {
            if existing.is_builtin {
                return Err("cannot modify builtin preset".into());
            }
            *existing = new_preset.clone();
        } else {
            store.presets.push(new_preset.clone());
        }
        let path = crate::screenshot::data_path("persona.json");
        let json = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())?;
        Ok(new_preset)
    }

    pub fn delete_custom_persona(&self, id: &str) -> Result<(), String> {
        let mut s = self.state.lock();
        let store = s.personas.as_mut().ok_or("personas not loaded")?;
        let preset = store.presets.iter().find(|p| p.id == id)
            .ok_or_else(|| format!("persona not found: {}", id))?;
        if preset.is_builtin {
            return Err("cannot delete builtin preset".into());
        }
        store.presets.retain(|p| p.id != id);
        if store.active == id {
            // v5.9.27 (老板 9/23 拍板"首装默认通用接待"): 删的是 active 人设 → 回退通用接待
            //   (pack_common; 旧回退 microai_sales 会把商家机器人翻成微客AI销售, 与默认人设矛盾)
            store.active = "pack_common".to_string();
        }
        let path = crate::screenshot::data_path("persona.json");
        let json = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// 调 /license-server/api/llm/chat (OpenAI 兼容), 失败 fallback KB answer
    /// 老板 8/19 10:38+ 拍 vision 自动: body 含 image_url → glm-4v-flash, 否则 glm-4-flash (后端自动检测)
    ///   (模型选型后已收归服务端统一, 9/13 实锤 UPSTREAM_MODEL=qwen3.7-flash, 客户端零 model 字段)
    pub fn ai_call(&self, req: AiRequest) -> Result<String, String> {
        Ok(self.ai_call_media(req)?.text)
    }

    /// P11 (老板 8/30 16:14 拍板 B): 模块级便利函数, 拿当前 active persona 的 system_prompt
    /// reply_pipeline.rs 调用, 给白名单 persona 字段空时兜底
    /// 失败兜底: 返回 17 字符的硬编码提示 (跟 P11 之前等价)
    pub fn get_active_system_prompt_or_default(&self) -> String {
        // 复用 self.state 里已加载的 (init 时 load_personas 灌进去的)
        // 避免每次都重新读盘
        let s = self.state.lock();
        if let Some(p) = &s.personas {
            if let Some(active) = p.get_active() {
                return active.system_prompt.clone()
                    + &identity_block(active)
                    + &persona_examples_block(&active.examples);
            }
        }
        // 状态里没有, 走一次盘
        drop(s);
        PersonaStore::load()
            .get_active_system_prompt()
            .unwrap_or_else(|| {
                crate::runtime_log::warn("[persona] persona.json 加载失败或 active 预设不存在, 用 17 字符兜底");
                // A26(老板 9/3 拍板 A+B) 补: 去"AI 助手"自称
                "你是店里的接待, 帮老板看微信消息, 像真人一样短句口语回复".to_string()
            })
    }

    /// Phase D: 返回 text + media_refs (AI 按联系人要求发文件/图片)
    /// 解析 AI 回复中的 [SEND_FILE:相对路径] / [SEND_IMAGE:相对路径] 标记
    pub fn ai_call_media(&self, req: AiRequest) -> Result<AiReply, String> {
        // 老板 8/26 12:59 拍板: 套餐未激活 → 所有回复走兜底, 不调云端 AI
        // UI 会提示 "未激活状态, 回复均为兜底回复"
        if !crate::auth::license_active_cached() {
            let _ = &req; // 未激活不消耗上下文
            return Ok(AiReply {
                text: crate::auth::fallback_reply().to_string(),
                media_refs: vec![],
                degraded: true, // A30: 兜底文案禁入语义缓存
            });
        }

        // 1. 构造 messages (persona system + context history + user + media 可用清单)
        // A26(老板 9/3 拍板 A+B) A1/P0 修复: 旧版完全不读 req.persona, 导致
        //   reply_pipeline.rs build_prompt_v2 组装的完整 system (白名单逐联系人人设 +
        //   客户画像 + KB InPrompt + 元数据) 被静默丢弃, 全局兜底覆盖一切。
        // 语义约定 (5 处 AiRequest 构造点已逐一核查):
        //   - req.persona 为完整 prompt → 必须采用。判据用字节长度 > 50:
        //     pipeline L471/L503 传 build_prompt_v2 产物(数百字节), kb_suggest L255
        //     传"你是关键词提取器..."短 prompt(UTF-8 56 字节) — 均 >50 被正确采用;
        //   - lib.rs L244 传 active_persona().id、profile.rs L168 / ai.rs L520 传 "default"
        //     这类纯 id (≤50 字节) 或空串 → 走全局 active persona 兜底, 防 id 误当 prompt。
        let mut system = if !req.persona.trim().is_empty() && req.persona.len() > 50 {
            req.persona.clone()
        } else {
            // v5.6.0 (9/6 老板拍板): 兜底路径也拼身份 4 字段块 (姓名/性别/生日/籍贯)
            let ap = self.active_persona();
            ap.system_prompt.clone()
                + &identity_block(&ap)
                + &persona_examples_block(&ap.examples)
        };

        // B1(老板 9/3 拍板): 标点/语气注入改函数化 + 语气词预算制, 详见 inject_style_rules
        inject_style_rules(&mut system, &req.chat_id);

        // 1.1 附加发送资料库清单 (A33 双库: 只注入发送库 — 物理隔绝学习素材外发)
        let media_hint = crate::media::media_list_send();
        if !media_hint.is_empty() {
            let mut hint = String::from(
                "\n\n[可发送资料库, 客户索要资料时按需发送, 只允许发送下面列出的文件]:\n",
            );
            let ex = &media_hint[0];
            let ex_rel = ex.source_ref.splitn(2, ':').nth(1).unwrap_or("");
            let ex_tag = if ex.kind == "image" { "SEND_IMAGE" } else { "SEND_FILE" };
            for m in &media_hint {
                let rel = m.source_ref.splitn(2, ':').nth(1).unwrap_or("");
                let tag = if m.kind == "image" { "SEND_IMAGE" } else { "SEND_FILE" };
                hint.push_str(&format!("- {}: {} → [{}:{}]\n", m.filename, m.kb_q, tag, rel));
            }
            // 9/21 晚与云端 brain.js mediaRulesBlock 同步 (铁律: 模板两边一致)。
            //   实锤: 纯"不要"式长规则 qwen 概率性不守 (明确索要 3 发只中 2),
            //   重构 = 判定流程化 + 清单首项真实示例锚点 + "口头承诺不带标记=失败"。
            hint.push_str(&format!("[发送判定 — 每条客户消息都必须先过这一步, 与回复长短无关]:\n\
                           第一步: 客户有没有开口要资料? 算「要」的: 提到资料名/文件名 (如\"报价单\"), 或说\"发我一份\"\"发个XX\"\"把XX发来\"\"给我一份\"。\n\
                           不算「要」的: 只是问价格、问产品、问功能、闲聊 → 只用文字回复, 绝不追加任何标记 (防骚扰铁律, 不能违反)。\n\
                           第二步: 判定=「要」→ 回复末尾必须追加对应标记: 先换行, 标记单独占一行, 把清单里那个方括号串原样照抄 (一字不改)。\n\
                           只说\"好嘞这就发你\"却不带标记 = 任务失败 = 骗客户, 绝不允许。标记是回复的一部分, 不是可选项。\n\
                           判定只看上面清单的文件名: 客户要的与任一文件名相同或明显指同一份 (如\"报价单\"=产品报价单.txt) → 直接发, 不要反问, 不要被知识库内容带偏。\n\
                           客户要的资料清单里没有 → 回复: 目前没有这份资料, 我让人补上。不追加标记, 绝不编造路径。\n\
                           学习类资料(不在上表)任何时候都不发送。\n\
                           示例: 客户说\"把{}发我一份\" → 你的回复形如 (第一行说法可以自然变化, 第二行标记必须原样照抄):\n\
                           好嘞 这就发你\n[{}:{}]",
                ex.filename, ex_tag, ex_rel));
            system.push_str(&hint);
        }

        let messages = crate::context::CONTEXT.build_messages(
            &req.chat_id,
            &system,
            &req.query,
            &req.images,  // A11-A: 带图时最后一条 user 转 content 数组
        );

        // 2. 构造 wechatbot-ai 请求 (老板 8/28 00:36+ 拍 A: 接自己的 wechatbot-ai /api/ai/chat)
        //   v5.35.1 (老板 9/1 12:53+ 铁令): key 不在客户端, 全部走老板云端代理 (wechatbot-ai)
        //   云端代理内部持 key + 调 Qwen3.8-Flash, 客户端只发业务请求 + JWT
        //   服务端格式: {message: {messages, model?, max_tokens?, temperature?}} (message 嵌套)
        //   A1(老板 9/2 拍板): 不传 model, 服务端统一决定 (旧版硬编码 glm-4-flash 致 DashScope 404)
        // A30-D16(老板 9/3 拍板): max_tokens 256→128 — 微信回复常态 ≤40 字,
        //   256 是旧版对标 alpha9 的遗留值, 输出费直接砍半.
        //   (A27 拆条单段 ≤90 字 ≈ 90~120 token, 128 上限仍够发一条气泡;
        //    拆条场景每段独立调用, 不会因截断丢第二段)
        // A31(9/4): 提取类 (reply_style=json) 4096 — 实测 15 行密集价目 ≈60 卡,
        //   2048 被打满截断致 parse_cards=0; 4096 + 紧凑 JSON 指令兜住 1200 字块
        // 2026-12-04(老板令"给客户发半截话"): 128→512。history.db 全量 620 条实锤
        //   历史最长 5 条全部卡在 118~120 字 (9/27~12/4 横跨 3 个月) = 128 token
        //   硬截指纹; brain 云脑链无拆条, decide 一次出全文顶得更死。
        //   max_tokens 是保险丝不是软引导 — 实际输出长度仍由 STYLE_RULES 压短,
        //   上限抬高不抬输出费 (按实际生成计费)。
        let inner = serde_json::json!({
            "messages": messages,
            "max_tokens": if req.reply_style == "json" { 4096 } else { 512 },
            // A31(9/4 复测): 提取类降 0.2 — 0.7 下同块拆卡粒度漂移 (15 卡 ↔ 60 卡), 低温稳定
            "temperature": if req.reply_style == "json" { 0.2 } else { 0.7 },
        });
        let body = serde_json::json!({ "message": inner });

        // 3. 拿 endpoint (恢复 dingdang.asia/ai-proxy 走老板云端代理)
        let endpoint = read_config_endpoint()
            .ok_or("config.json ai.endpoint missing")?;
        let url = format!("{}/api/ai/chat", endpoint.trim_end_matches('/'));

        // 4. 调 (带 Authorization: Bearer <JWT>, 老板云端代理验签 HS256)
        //   v5.35.1: 恢复 ensure_token() JWT 链路 (key 在云端, 客户端不持)
        //   v5.8.16 (9/14 P0): 令牌改成**每次调用现拿** (send_once 收 token 入参),
        //     这样收到 401 时能作废本地令牌 + 重新登录 + 用新令牌重试一次。
        //     旧码把 token 固定在闭包外: 一旦云端判令牌失效, 整条回复链会一直用死令牌,
        //     直到客户重启软件 (老板机 9/14 实测 14:38→18:11 全 401)。
        crate::runtime_log::debug(&format!("[ai] use JWT (endpoint={})", endpoint));

        // v5.32 P1-12 修复: HTTP 失败重试 1 次 (429/5xx 网络抖动, 老板实测偶尔丢消息)
        //   解析失败 (parse_and_fallback_media) 不重试 — 那是云端返回格式问题, 重试无意义
        let send_with = |token: &str| -> Result<(reqwest::StatusCode, String), String> {
            // A31: 结构化提取 (reply_style=json) 走 90s 慢客户端; 普通回复 30s 快速失败+重试不变
            // v5.8.8: 客户端可能是 None (构造失败) → 该轮返回 Err, 由上层 mock 兜底
            let http = if req.reply_style == "json" { &self.http_slow } else { &self.http }
                .as_ref()
                .ok_or_else(|| "AI 通道不可用 (HTTP 客户端构造失败)".to_string())?;
            let resp = http.post(&url)
                .json(&body)
                .bearer_auth(token)
                .send()
                .map_err(|e| format!("ai send: {}", e))?;
            let s = resp.status();
            let t = resp.text().map_err(|e| format!("ai read: {}", e))?;
            Ok((s, t))
        };
        // v5.8.16 P0: 认证类失败 (401/403) 走一次"作废+重登+重试";
        //   其余错误原样抛 (不白白多打一次请求)。
        let (status, text) = self
            .send_authed(|token| send_with(token))
            .map_err(|e| format!("ai HTTP 调用失败: {}", e))?;
        if !status.is_success() {
            // v5.8.18 (老板 9/14 "到期需要强制停止AI回复"): 云端对"确定的到期/未激活"回 402
            //   `license_expired`。在这里就记下本地状态, 让回复链**立即停发**(不发兜底话术),
            //   后续消息也不必再白打一次上游。
            //   刻意不用 403 —— send_authed 会把 403 当令牌失效去重登重试, 那是无谓的。
            if status.as_u16() == 402 || text.contains("license_expired") {
                let msg = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(str::to_string))
                    .unwrap_or_else(|| "套餐已到期，AI 回复已停止，续费后自动恢复".to_string());
                crate::runtime_log::warn(&format!("[ai] 云端判定套餐到期 (HTTP 402) → 本地停发: {msg}"));
                crate::limits::set_license_inactive(&msg);
                return Err(format!("license_expired: {}", msg));
            }
            // 12-02 (老板令「额度用完就不能自动回复了」): 云端额度硬闸对月池/日池耗尽回 429
            //   (error=quota_monthly/quota_daily, server.js consume 拒单)。旧行为: 429 被当
            //   "云端忙" → Err → pipeline mock 兜底「行 我看到啦」照发 = 用完还在回的漏网洞。
            //   现在: 置权威耗尽标志 (limits::note_cloud_reject, 下一条起闸直接 skip),
            //   本条错误串带 quota_exhausted 供 pipeline 在 mock 兜底前复查停发。
            //   注意与 rate_limit(请求过快)区分: 那只认 quota_* 错误码, 限流仍走原重试语义。
            if status.as_u16() == 429 {
                let err_code = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string));
                if matches!(err_code.as_deref(), Some("quota_monthly") | Some("quota_daily")) {
                    let code = err_code.unwrap();
                    crate::limits::note_cloud_reject(&code);
                    return Err(format!("quota_exhausted: {}", code));
                }
            }
            return Err(format!("ai HTTP {}: {}", status.as_u16(), &text.chars().take(200).collect::<String>()));
        }
        // 成功即授权有效 → 解除本地停发 (客户续费后无需重启软件)
        if crate::limits::license_state() != "active" {
            crate::limits::set_license_active();
        }
        // 12-02: 成功调用 = 云端明确还有额度 → 清除权威耗尽标志 (续费/购包/跨日自愈)
        crate::limits::note_cloud_accept();
        self.parse_and_fallback_media(text, &req)
    }

    /// v5.8.16 P0: 带"网络失败重试 1 次 + 令牌失效自愈"的发送。
    ///   顺序: 拿令牌 → 发 → (网络错) 200ms 后重发 → (401/403) 作废+重登+用新令牌重发一次。
    fn send_authed<F>(&self, send_with: F) -> Result<(reqwest::StatusCode, String), String>
    where
        F: Fn(&str) -> Result<(reqwest::StatusCode, String), String>,
    {
        let fire = |token: &str| -> Result<(reqwest::StatusCode, String), String> {
            match send_with(token) {
                Ok(v) => { crate::stats::record_llm_call(); Ok(v) }
                Err(e) => {
                    crate::runtime_log::warn(&format!("[ai] HTTP 失败: {}, 200ms 后重试", e));
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    let v = send_with(token).map_err(|e2| format!("{} (重试仍失败)", e2))?;
                    crate::stats::record_llm_call();
                    Ok(v)
                }
            }
        };
        crate::auth::AUTH_CLIENT.with_token_retry(|token| {
            let (s, t) = fire(token)?;
            let code = s.as_u16();
            if code == 401 || code == 403 {
                // 交给 with_token_retry 判成认证失败 → 重登后重发
                return Err(format!(
                    "ai HTTP {}: {}",
                    code,
                    &t.chars().take(200).collect::<String>()
                ));
            }
            Ok((s, t))
        })
    }

    fn parse_and_fallback_media(&self, body: String, req: &AiRequest) -> Result<AiReply, String> {
        let parsed: OpenAiResp = serde_json::from_str(&body)
            .map_err(|e| format!("ai parse: {} body={}", e, &body.chars().take(200).collect::<String>()))?;
        if let Some(err) = parsed.error {
            eprintln!("[WechatAIBot-Rust] ai biz error: {:?}", err);
            // A26(老板 9/3 拍板 A+B): 兜底文案拟人化 —— 旧文案 "[AI 暂不可用, 已切换本地知识库]"
            //   直接暴露 AI/知识库字样必穿帮; 优先用 kb_answer, 无则随机短句变体
            let text = req.kb_answer.clone().unwrap_or_else(|| rot_pick(&[
                "这个我给您确认下 稍后回您",
                "嗯 这个我再核实一下 马上回你",
                "稍等哈 我查下再答复你",
            ]).to_string());
            return Ok(AiReply { text, media_refs: vec![], degraded: true });
        }
        let content = parsed.choices.into_iter().flatten()
            .filter_map(|c| c.message)
            .filter_map(|m| m.content)
            .next()
            .unwrap_or_default();
        let raw = content.trim().to_string();
        if raw.is_empty() {
            // A26(老板 9/3 拍板 A+B): 兜底文案拟人化 —— 人设明文禁"亲", 换自然短句变体
            let text = req.kb_answer.clone().unwrap_or_else(|| rot_pick(&[
                "在的 我看下哈",
                "收到 我看一眼",
                "在忙 这就看下你的消息",
            ]).to_string());
            return Ok(AiReply { text, media_refs: vec![], degraded: true });
        }

        // A30-6 完整版: 记真 token (云端未透传 usage 时跳过, 只有计数)
        if let Some(u) = parsed.usage {
            crate::stats::record_llm_usage(u.prompt_tokens, u.completion_tokens);
        }

        // 解析 [SEND_FILE:path] / [SEND_IMAGE:path] 标记, 从回复中剥离
        let (text, media_refs) = extract_media_refs(&raw);

        // 5. 写入上下文 (user + assistant 两条, 不含标记)
        // v5.8.8 (9/13 P1-7 修复): 这里此前推的是**净化前**原文 —— ai_call 在 pipeline 剥 ⟦记⟧、
        //   跑出口闸**之前**就把 assistant 原文写进 CONTEXT (还会落盘并回灌后续 10 轮),
        //   于是"内部标记"和"已办结话题"能从上下文复活: 画像净化/RAG 滤旧账/出口闸三处都罩了,
        //   唯独上下文这条通道没罩 (注释写的"不含标记"是意图, 代码没做)。
        //   现在: 入上下文前先剥台账标记行, 再按台账已办结话题剥分句。返回值 text 保持原样
        //   (pipeline 还要靠那条标记入账, 不能在这里吞掉)。
        let chat_id = req.chat_id.clone();
        let ctx_profile = crate::profile::profile_get(&chat_id);
        let (text_no_ledger, _) = crate::profile::extract_ledger_line(&text);
        let text_for_ctx = crate::profile::strip_closed_topics(&text_no_ledger, &ctx_profile.ledger);
        // 9/20 老板拍板(上下文瘦身): 入历史用 context_user_text (主回复链 = 原始客户消息),
        //   缺失时回退 query —— 辅助调用 (改写/建议/事实卡) 的 query 本身就是短指令或原话。
        //   ⚠ 主回复链绝不能走回退: query 是整段 user prompt (KB 块 + RAG 教材 + 元数据),
        //   存进历史会把上一轮的教材当"客户说过的话"回灌后续 10 轮 (体积膨胀 + 语义污染)。
        let ctx_user = req.context_user_text.clone().unwrap_or_else(|| req.query.clone());
        let user_msg = crate::context::ChatMessage { role: "user".into(), content: ctx_user };
        let asst_msg = crate::context::ChatMessage { role: "assistant".into(), content: text_for_ctx };
        crate::context::CONTEXT.push(&chat_id, user_msg);
        crate::context::CONTEXT.push(&chat_id, asst_msg);
        Ok(AiReply { text, media_refs, degraded: false })
    }
}

/// 风格注入 — v5.9.27 第一性原理减法 (老板 9/23 "过度提示词就是限制AI的智力发挥"):
///   旧版 13 条风格规则 + 推进/称谓/语言三独立块 ≈940 字, 规则越多小模型遵守越概率化,
///   每条微管理 (语气词配额/开头多样性/两步走算法/推进节拍/标点清单) 都在稀释真正的硬约束。
///   减到 6 行 ≈300 字, 只留三类:
///   ①事故/老板裁决换来的硬约束: 称谓禁亲您、哈少用、不编造+NEED_BOSS、连发合并
///   ②产品机制: 1~2 句、发图按图回
///   ③一条好/差正例 (示例教学优于规则堆叠); 语言跟随并入末行。
///   拟人交给 persona + 知识库示例 + style_variant 微风格 (代码级, 仍在)。
///   9/23 客户机"揪着一个点回复"事故: [推进对话] 块整块删过头 — 防重复(recent_replies
///   拦原样复读) ≠ 防纠缠(话题节拍), 两维正交, 删掉推进块后防纠缠对全员归零。
///   修: 补回一行 "别揪着一个点不放", 其余推进节拍仍不恢复。
///   ⚠与 brain.js STYLE_RULES 逐字节对齐, 改一边必须同步另一边。
///   12-03 (老板令「参考叮当小宝CS的提示词工程, 优化微客」) 两侧归一取超集 + 参考叮当
///   ai_reply.py 补三行: ①口径锁定 (知识库口径不因砍价/加条件松口, 12-02 平台感知改写同源)
///   ②内部机制词禁令 (叮当安全规则13: 绝不出现「知识库/AI/模型/系统」等词, 说出来=穿帮)
///   ③云端 5.9.33 的标记后必须另有正文补齐到本地 (清历史漂移, 引号归一「」)。
///   12-03 老板拍板修正 (微客≠电商客服): 电商可出现"转人工"(那是正常机制), 微客的人设是
///   真人本人/店内接待, **绝不说转人工/人工客服** —— 那等于承认之前不是真人在聊;
///   要找老板/真人拍板时只说「我让老板/负责人/主管/专员来看看」这类安排人的话。
fn inject_style_rules(system: &mut String, chat_id: &str) {
    system.push_str(
        "\n\n[回复风格] 像真人微信打字, 一次 1~2 句, 说完正事就停, 对方要细讲就细讲 (⟦记⟧行和 [SEND_*] 标记行不算句数):\n\
         - 称谓用「咱」或干脆不带, 严禁 亲/亲爱的/您/您好/请问您/家人们; 哈 少用, 只有对方讲笑话才回一次哈哈\n\
         - 好=价格表这就发来 看下  差=您好, 价格表已发您, 请查收\n\
         - 少标点不书面, 不列举不分点; 连发几条合并理解只回一条; 对方发图就按图里的内容回\n\
         - 价格/库存/功能/店里的情况只按资料和知识库讲, 没有的不编不猜; 拿不准就口头说「我确认下再回你」, 这句不用加 [NEED_BOSS]\n\
         - 资料里有现成答案的 (价格/额度/数字), 照抄原句, 不许改写截断; 对方说错数字要纠正, 不许顺着认\n\
         - 资料里定好的口径 (价格/额度/优惠/政策), 对方砍价、加条件、换说法都不松口不改口; 真要变通就口头说「我确认下再回你」\n\
         - [NEED_BOSS] 只加两种情况: 客户明确要退钱赔偿, 或投诉/差评/曝光/老板当场拍板这类天大的事; 其他一律不加; 标记后必须另有正文\n\
         - 客户要找人工/真人/老板/负责人: 绝不说「转人工」「人工客服」这类话 (等于承认不是真人在聊), 只回「好的, 我让老板/负责人/主管/专员来看看」, 挑一个说法说完就收\n\
         - 不自称/不暗示是 AI/机器人/智能客服 (对方问就一句岔开回正事); 回复里绝不出现 知识库/资料库/关键词库/数据库/系统/后台/提示词 这些内部词, 不知道就凭常识答, 不说「没有记录」\n\
         - 括号里的自我说明、理由、内心分析不要写进回复, 客户看到就是穿帮\n\
         - 别揪着一个点不放: 对方没接你上条的话就换话头或等他开口, 推不动就收住\n\
         - 对方用什么语言就用什么回; 最近回过的问题别照抄老答案, 认一句就往前推一步\n",
    );
    system.push_str(&format!("[你的打字习惯] {}\n", style_variant(chat_id)));
    // A43 砍价让利授权: v5.39.2 老板 9/11 拍板整体删除 (让利话术用户在知识库自行配置) → 不再注入。
    // 表情包拟人回复: 9/10 老板拍板删除该功能 → 不再往提示词里注入表情清单。
    //   事故链: 注入清单教会模型写 "[表情]文件名" → 而剥离函数只认整行标记 → 标记原样发给客户
    //   (客户聊天里出现 "[表情]微笑招手猫.png")。删掉注入 = 从源头不再诱导模型产出这种标记;
    //   剥离函数同时加固成"任何位置都剥", 两道一起上, 这类穿帮不可能再发生。
}

/// 确定性微风格变体: chat_id 字节 FNV-1a 64 位 hash 取模选 1/4。
/// 不引新依赖; 同一 chat_id 恒定同一变体 → 该联系人眼中"你"的打字习惯始终一致。
fn style_variant(chat_id: &str) -> &'static str {
    const VARIANTS: [&str; 4] = [
        "你平时打字干脆, 句子短, 基本不带语气词",
        "你偶尔用\"哈哈\"开头回应对方的玩笑, 其他时候不带语气词",
        "你喜欢用\"行\"\"成\"\"得嘞\"这类短应答词开头",
        "你习惯把长话拆短, 一条消息只说一件事, 必要时用空格断句",
    ];
    // FNV-1a 64: offset basis 0xcbf29ce484222325, prime 0x100000001b3
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in chat_id.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    VARIANTS[(h % 4) as usize]
}

/// A26(老板 9/3 拍板 A+B): 兜底文案变体选择器 —— 进程内原子计数轮换, 不引 rand 依赖。
/// 连续两次走同一兜底分支时必然换措辞(防"复制粘贴感"穿帮); pub(crate) 给
/// reply_pipeline.rs / auth.rs 复用, 三文件锁定改动范围。
pub(crate) fn rot_pick<'a>(variants: &'a [&'a str]) -> &'a str {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    variants[(n % variants.len() as u64) as usize]
}

/// A38 发布安全: 默认 endpoint base64 编码, 启动时解码 (防 strings 直接提取品牌/云端)
const DEFAULT_AI_ENDPOINT_B64: &str = "aHR0cHM6Ly9kaW5nZGFuZy5hc2lhL2FpLXByb3h5";

fn b64_dec(s: &str) -> String {
    use base64::Engine;
    String::from_utf8_lossy(&base64::engine::general_purpose::STANDARD.decode(s).unwrap_or_default()).into_owned()
}

/// v5.7.7: config.json 不再作为安装包资源(防升级覆盖用户登录/设置), 全新安装可能无此文件。
///   但 auth 的写盘函数用 `read_to_string(&path)?` → 文件缺失会失败 → 首次登录挂。
///   故启动时若缺失则种子写入出厂默认(与旧打包版内容一致); **已存在则绝不动** (保护用户数据)。
pub fn ensure_config_seed() {
    let path = crate::screenshot::data_path("config.json");
    if path.exists() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match serde_json::to_string_pretty(&config_seed_value()) {
        Ok(s) => {
            if let Err(e) = std::fs::write(&path, s) {
                crate::runtime_log::warn(&format!("[config] 种子 config.json 写入失败: {}", e));
            } else {
                crate::runtime_log::info("[config] 全新安装: 已种子写入默认 config.json");
            }
        }
        Err(e) => crate::runtime_log::warn(&format!("[config] 种子 config.json 序列化失败: {}", e)),
    }
}

/// 出厂默认 config.json (纯函数, 可单测): 与旧打包版 src-tauri/data/config.json 内容一致。
pub(crate) fn config_seed_value() -> Value {
    serde_json::json!({
        "ai": {
            "endpoint": b64_dec(DEFAULT_AI_ENDPOINT_B64),
            "reply_style": "warm",
            "ai_name": "小智",
            "kb_enabled": true
        }
    })
}

/// 读 config.json 的 ai.endpoint
/// 8/25 老板拍板: 默认 https://dingdang.asia/ai-proxy (走 6000 wechatbot-ai + 5 key 池)
/// v5.34 (老板 9/1 11:09+ 拍 C): pub 给 vision.rs 复用, 避免两边默认 fallback 不一致
/// v5.35.1 (老板 9/1 12:53+ 铁令): 恢复 dingdang.asia 默认 (key 全在云端, 客户端不持)
/// A38 (发布安全): 默认 base64 编码, 防 strings 直接提取
pub fn read_config_endpoint() -> Option<String> {
    let path = crate::screenshot::data_path("config.json");
    // v5.7.7: config.json 不再是安装包资源(避免升级覆盖用户登录/设置), 全新安装可能无此文件。
    //   文件缺失/损坏/无 endpoint 字段 → 一律回内置默认(base64), 绝不再返回 None
    //   (旧写法 `read_to_string(&path).ok()?` 在文件缺失时直接 None → AI 报 "config.json ai.endpoint missing")。
    if let Ok(s) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(ep) = v.get("ai").and_then(|a| a.get("endpoint")).and_then(|e| e.as_str()) {
                let ep = ep.trim();
                // 12-01 安全审计: config.json 同用户可写 —— 非官方域名一律不认 (防把聊天/图片外发),
                //   开发构建放行 (本机联调自建代理)。
                if !ep.is_empty() && (cfg!(debug_assertions) || crate::auth::is_official_service_url(ep)) {
                    return Some(ep.to_string());
                }
                crate::runtime_log::warn(&format!(
                    "[security] 忽略非官方 AI endpoint 配置 ({}), 改用内置默认",
                    ep.chars().take(80).collect::<String>()
                ));
            }
        }
    }
    Some(b64_dec(DEFAULT_AI_ENDPOINT_B64))
}

/// v5.38.6b (老板 9/10 拍板): 回声闸命中后"换个说法"而不是拦截 — 老板实锤"发任何信息都不回复",
///   沉默比复读更糟。独立小请求 (纯文本, 无 KB 无图), 12s 短超时 (换说法不值得吃 45s 预算);
///   失败/超时返回 Err, 调用方 (watcher 回声闸) 放行原回复。
pub fn rewrite_variant(text: &str) -> Result<String, String> {
    let system = "你是微信聊天助手。把下面这句话换一种说法: 意思完全一样, 口吻像真人随手打字, \
        长度相近, 不用句号, 不加引号, 不解释。只输出换说法后的那一句。".to_string();
    let user = text.to_string();
    let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
    let spawned = std::thread::Builder::new().name("echo-rewrite".into()).spawn(move || {
        let req = AiRequest {
            query: user,
            kb_answer: None,
            persona: system,
            chat_id: "echo_rewrite".into(),
            reply_style: "warm".into(),
            ai_name: "小智".into(),
            images: vec![],

            context_user_text: None,
        };
        let _ = tx.send(AI_CLIENT.ai_call_media(req).map(|r| r.text.trim().to_string()));
    });
    match spawned {
        Ok(_) => match rx.recv_timeout(std::time::Duration::from_secs(12)) {
            Ok(r) => r,
            Err(_) => Err("rewrite 12s 硬超时".into()),
        },
        Err(e) => Err(format!("spawn: {}", e)),
    }
}

pub static AI_CLIENT: once_cell::sync::Lazy<AiClient> =
    once_cell::sync::Lazy::new(|| {
        let c = AiClient::new();
        c.load_personas();
        c
    });

// ====== Phase B: LLM 总结为结构化 KB ======
// 老板 8/24 21:36+ 拍"图片 OCR LLM 总结为结构化 KB"
// 输入: OCR 文本 / 文档段落 / 长文本 (≤ 2000 字)
// 输出: KbEntry { q, a, keywords, category, priority }
// 失败 fallback: q/a 用原文前 30/200 字, keywords 留空

/// 从 LLM 回复解析为 KbEntry (纯函数, 可单测)
pub fn parse_llm_kb_reply(reply: &str, fallback_text: &str) -> Result<crate::kb::KbEntry, String> {
    let cleaned = strip_markdown_fence(reply);

    // 尝试解析严格 JSON
    let parsed: Result<crate::kb::KbEntry, _> = serde_json::from_str(&cleaned);
    let mut entry = match parsed {
        Ok(e) => e,
        Err(_e) => {
            // 失败: 用原文前 30/200 字作为 q/a
            let q: String = fallback_text.chars().take(30).collect();
            let a: String = fallback_text.chars().take(200).collect();
            crate::kb::KbEntry {
                q: if q.is_empty() { "(无内容)".into() } else { q },
                a: if a.is_empty() { fallback_text.to_string() } else { a },
                keywords: vec![],
                category: "未分类".into(),
                priority: 3,
                source: "auto_raw".into(),
                created_at: now_unix(),
                checked_at: 0,
                source_ref: "".into(),
                scope: crate::kb::default_scope(),
            }
        }
    };

    // 兜底: q/a/keywords/category/priority 缺失/越界
    if entry.q.trim().is_empty() {
        entry.q = fallback_text.chars().take(30).collect::<String>().trim().to_string();
        if entry.q.is_empty() { entry.q = "(无问题)".into(); }
    }
    if entry.a.trim().is_empty() {
        entry.a = fallback_text.chars().take(200).collect::<String>().trim().to_string();
    }
    if entry.keywords.is_empty() {
        entry.keywords = extract_keywords_fallback(fallback_text);
    }
    if entry.category.is_empty() { entry.category = "未分类".into(); }
    if !(1..=5).contains(&entry.priority) { entry.priority = 3; }

    Ok(entry)
}

pub(crate) fn strip_markdown_fence(s: &str) -> String {
    let s = s.trim();
    if s.starts_with("```") {
        // 去掉 ```json ... ``` 包裹
        let body = s.trim_start_matches("```").trim_start_matches("json").trim_start_matches("JSON");
        body.trim_end_matches("```").trim().to_string()
    } else {
        s.to_string()
    }
}

fn extract_keywords_fallback(text: &str) -> Vec<String> {
    // 简化: 提取前 5 个 >= 2 字的独特词
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for w in text.split(|c: char| !c.is_alphanumeric() && c != '_') {
        if w.chars().count() >= 2 && !seen.contains(w) {
            seen.insert(w.to_string());
            out.push(w.to_string());
            if out.len() >= 5 { break; }
        }
    }
    out
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 调 LLM 总结文本为 KbEntry, 并写入自动 KB
/// source: "auto_image" / "auto_doc" / "auto_text"
/// source_ref: "image:相对路径" / "doc:相对路径" 等
pub fn llm_summarize_to_kb(text: &str, source: &str, source_ref: &str) -> Result<crate::kb::KbEntry, String> {
    if text.trim().is_empty() {
        return Err("empty text".into());
    }

    // 1. 限 2000 字 (LLM context)
    let text_trim = text.chars().take(2000).collect::<String>();

    // 2. Prompt (中文, 要求严格 JSON)
    let prompt = format!(
        "你是知识库提取专家。从以下文本提取 1 条结构化 KB 条目。\n\
         必须返回严格 JSON (不要 markdown 代码块):\n\
         {{\n\
           \"q\": \"客户可能问的问题 (10-30 字)\",\n\
           \"a\": \"答案 (50-200 字, 直接准确)\",\n\
           \"keywords\": [\"关键词1\", \"关键词2\", \"关键词3\"],\n\
           \"category\": \"产品|价格|服务|政策|其他\",\n\
           \"priority\": 1-5\n\
         }}\n\
         \n文本:\n{}",
        text_trim
    );

    // 3. 调 AI (复用 AI_CLIENT)
    let reply = AI_CLIENT.ai_call(AiRequest {
        query: prompt,
        kb_answer: None,
        persona: "default".into(),
        chat_id: format!("kb_summarize:{}", now_unix()),
        reply_style: "json".into(),
        ai_name: "KB".into(),
        images: vec![],

        context_user_text: None,
    })?;

    // 4. 解析
    let mut entry = parse_llm_kb_reply(&reply, &text_trim)?;

    // 5. 填入 source/source_ref/created_at
    entry.source = source.to_string();
    entry.source_ref = source_ref.to_string();
    entry.created_at = now_unix();

    // 6. 写入自动 KB
    crate::kb::kb_auto_add(entry.clone())?;

    // 7. 自动保存 (防止 EXE 退出丢失)
    let save_path = crate::screenshot::data_path("kb_auto.json");
    let _ = crate::kb::kb_auto_save(&save_path.to_string_lossy());

    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kb::KbEntry;

    // 2026-12-03: 人设 examples 必须真进提示词 (此前只在界面弹层展示, LLM 看不到)
    #[test]
    fn persona_examples_block_formats_and_caps() {
        use crate::kb_pack::PersonaExample;
        let mk = |q: &str, a: &str| PersonaExample { scene: "s".into(), q: q.into(), a: a.into() };
        // 空 → 空串 (老数据零行为变化)
        assert_eq!(persona_examples_block(&[]), "");
        // 空 q/a 被过滤
        assert_eq!(persona_examples_block(&[mk("", "在的"), mk("在吗", "")]), "");
        // 正常: 带标题 + 对方/你 两行
        let out = persona_examples_block(&[mk("在吗", "在的 啥事你说")]);
        assert!(out.contains("## 说话示例"));
        assert!(out.contains("对方：在吗"));
        assert!(out.contains("你：在的 啥事你说"));
        // 最多 3 条, 第 4 条丢弃
        let five = vec![mk("q1","a1"), mk("q2","a2"), mk("q3","a3"), mk("q4","a4")];
        let out = persona_examples_block(&five);
        assert!(out.contains("q3"));
        assert!(!out.contains("q4"));
        // 超长答案截 80 字 (防示例挤占 token)
        let long = "啊".repeat(200);
        let out = persona_examples_block(&[mk("问", &long)]);
        assert!(out.contains(&"啊".repeat(80)));
        assert!(!out.contains(&"啊".repeat(81)));
    }

    #[test]
    fn default_ai_endpoint_decodes_to_ai_proxy() {        // v5.7.7: config.json 不再入包(防升级覆盖用户数据), 全新安装须靠内置默认 endpoint。
        //   锁死 base64 默认解码 = https://dingdang.asia/ai-proxy (否则 read_config_endpoint 无文件时给错地址)
        assert_eq!(b64_dec(DEFAULT_AI_ENDPOINT_B64), "https://dingdang.asia/ai-proxy");
    }

    #[test]
    fn config_seed_has_required_fields() {
        // v5.7.7: 全新安装种子 config.json 必须含正确 endpoint (auth 写盘需文件存在)
        let v = config_seed_value();
        assert_eq!(v["ai"]["endpoint"], "https://dingdang.asia/ai-proxy");
        assert_eq!(v["ai"]["kb_enabled"], true);
        assert!(v["ai"]["ai_name"].is_string());
    }

    #[test]
    fn parse_strict_json() {
        let reply = r#"{"q":"Model 3 续航","a":"约 600km","keywords":["model3","续航"],"category":"产品","priority":4}"#;
        let e = parse_llm_kb_reply(reply, "fallback").unwrap();
        assert_eq!(e.q, "Model 3 续航");
        assert_eq!(e.a, "约 600km");
        assert_eq!(e.keywords, vec!["model3", "续航"]);
        assert_eq!(e.category, "产品");
        assert_eq!(e.priority, 4);
    }

    #[test]
    fn parse_markdown_fenced_json() {
        let reply = "```json\n{\"q\":\"价格\",\"a\":\"面议\",\"keywords\":[\"价格\"],\"category\":\"价格\",\"priority\":3}\n```";
        let e = parse_llm_kb_reply(reply, "fallback").unwrap();
        assert_eq!(e.q, "价格");
        assert_eq!(e.priority, 3);
    }

    #[test]
    fn parse_invalid_json_uses_fallback() {
        let reply = "not json at all";
        let fb = "这是 fallback 文本, 用于兜底";
        let e = parse_llm_kb_reply(reply, fb).unwrap();
        assert_eq!(e.source, "auto_raw");
        assert!(e.q.contains("fallback"));
        assert!(e.a.contains("fallback"));
    }

    #[test]
    fn parse_priority_out_of_range_clamped() {
        let reply = r#"{"q":"x","a":"y","keywords":[],"category":"","priority":99}"#;
        let e = parse_llm_kb_reply(reply, "fb").unwrap();
        assert_eq!(e.priority, 3);
    }

    #[test]
    fn parse_empty_fields_filled() {
        let reply = r#"{"q":"","a":"","keywords":[],"category":"","priority":0}"#;
        let e = parse_llm_kb_reply(reply, "fb text 内容").unwrap();
        assert!(!e.q.is_empty());
        assert!(!e.a.is_empty());
        assert!(!e.keywords.is_empty());
    }

    #[test]
    fn kb_entry_serialization() {
        let e = KbEntry {
            q: "test".into(), a: "test a".into(),
            keywords: vec!["k1".into()],
            category: "test".into(),
            priority: 3,
            source: "auto_image".into(),
            created_at: 1234567890,
            checked_at: 0,
            source_ref: "image:foo.png".into(),
            scope: "shared".into(),
        };
        let json = serde_json::to_string(&e).unwrap();
        let e2: KbEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(e.q, e2.q);
        assert_eq!(e.source, e2.source);
        assert_eq!(e.source_ref, e2.source_ref);
    }

    #[test]
    fn extract_media_refs_parses_file_and_image() {
        let reply = "好的，这是资料\n[SEND_FILE:data/media/files/价格表.pdf]\n[SEND_IMAGE:data/media/images/model4.png]";
        let (text, refs) = extract_media_refs(reply);
        assert_eq!(text, "好的，这是资料");
        assert_eq!(refs, vec!["data/media/files/价格表.pdf", "data/media/images/model4.png"]);
    }

    #[test]
    fn extract_media_refs_keeps_plain_reply() {
        let (text, refs) = extract_media_refs("普通回复");
        assert_eq!(text, "普通回复");
        assert!(refs.is_empty());
    }

    #[test]
    fn extract_media_refs_handles_inline_bracket() {
        // 标记独立一行是规范 (AI prompt 已要求), inline 场景剥离后正文保留
        let (text, refs) = extract_media_refs("[SEND_FILE:data/a.txt]\n正文继续");
        assert_eq!(text, "正文继续");
        assert_eq!(refs, vec!["data/a.txt"]);
    }

    #[test]
    fn extract_media_refs_strips_inline_marker_same_line() {
        // 老板 9/9 实测原句: 标记与正文同行 → 旧版整串发给客户
        let (text, refs) = extract_media_refs("发张自拍哈 [SEND_IMAGE:data/media_send/images/自拍照.jpeg]");
        assert_eq!(text, "发张自拍哈");
        assert_eq!(refs, vec!["data/media_send/images/自拍照.jpeg"]);
    }

    #[test]
    fn extract_media_refs_inline_mixed_with_standalone() {
        let reply = "先看这个 [SEND_IMAGE:data/media_send/images/a.png]\n再看这份资料\n[SEND_FILE:data/media_send/files/b.pdf]";
        let (text, refs) = extract_media_refs(reply);
        assert_eq!(text, "先看这个\n再看这份资料");
        assert_eq!(refs, vec!["data/media_send/images/a.png", "data/media_send/files/b.pdf"]);
    }

    #[test]
    fn extract_media_refs_keeps_malformed_marker_as_text() {
        // 无闭合括号 / 空路径 → 不当标记处理, 正文不丢
        let (text, refs) = extract_media_refs("在的 [SEND_IMAGE:] 稍等 [SEND_FILE:data/x.txt");
        assert_eq!(text, "在的 [SEND_IMAGE:] 稍等 [SEND_FILE:data/x.txt");
        assert!(refs.is_empty());
    }

    #[test]
    fn extract_media_refs_keeps_plain_bracket_text() {
        let (text, refs) = extract_media_refs("价格[含税]是 100 元");
        assert_eq!(text, "价格[含税]是 100 元");
        assert!(refs.is_empty());
    }
}

// A26(老板 9/3 拍板 A+B) 补: 删除死代码 build_prompt (旧版 prompt 脚手架).
//   删前二次核实全 crate 无 `build_prompt(` 调用 (build_prompt_v2 与
//   kb_context_builder.rs 的私有 build_prompt_block 均是不同函数, 不受影响).
//   其 "你是微信 AI 客服" 自称 + "用户:/回复:" 机器味脚手架一并清除.

// ────────────────────────────────────────────────────────────────────
// Phase 2: 新版 build_prompt_v2 - 严格对标 alpha9 WechatAIBot.AI/PromptBuilder.cs
// 8/15 02:56+ 老板拍板: KB 命中, 提示词 + KB 一起给 AI 作为上下文
// 8/15 03:00+ 老板拍板: KB Direct 模式直接用 KB 答案, 不调 LLM
// 8/15 03:00+ 老板拍板: RAG 历史相似条拼到 user message 后面
// ────────────────────────────────────────────────────────────────────

use crate::history_store::{HistoryItem, ChatMetadata};
use crate::kb_context_builder::KbContext;

// ── v5.9.13 教材垃圾指纹 (老板 9/19 晚「全部修复」令) ──────────────────────
//   9/19 19:1x 实锤: 两台都挂微客AI 的机器互发消息, 学习/RAG 把对方 AI 的输出记成
//   教材, "这图19:13是电脑版微信界面, 说明软件在本地电脑正常运行没抽风" 这类
//   **场景性碎片**(离开当时那张截图就毫无含义)被当范文喂给 LLM → 照句式现编时间戳
//   复读 (那一轮对话根本没图)。v5.9.10 洗的是教材里的表情, 这一版洗**内容**。
//
/// 教材垃圾指纹 (纯函数, RAG 洗白与学习准入共用): 命中 = 这条文本不许当范文。
///   判据全部是确定性字面/形态匹配, 零 LLM 调用:
///   ① "这图" —— 指着一张我们看不到的图说话, 学它必产出幻觉;
///   ② OCR 占位/系统消息 ("[配图]" "撤回了" "对方已取消" "转文字”4"" …) —— 不是人话;
///   ③ 内部发送标记 "[SEND_" —— 永不该出现在教材里;
///   ④ 钟点时间 (19:13 形态) + 画面叙述词 —— "这图19:16显示软件正在检查更新版本" 家族。
///      只有时间戳不带叙述词的不拦 ("我 19:13 到店" 是正常话)。
pub(crate) fn textbook_junk_hit(s: &str) -> bool {
    const LITERAL_HITS: [&str; 12] = [
        "这图",
        "[配图]",
        "[图片]",
        "[文件]",
        "[链接]",
        "[视频]",
        "[动画表情]",
        "撤回了",
        "对方已取消",
        "[SEND_",
        "转文字\"",
        "转文字”",
    ];
    if LITERAL_HITS.iter().any(|k| s.contains(k)) {
        return true;
    }
    if has_clock_time(s) {
        const SCENE_WORDS: [&str; 8] = ["图", "截图", "界面", "窗口", "版本", "显示", "软件", "电脑"];
        if SCENE_WORDS.iter().any(|w| s.contains(w)) {
            return true;
        }
    }
    false
}

/// "19:13" / "9:05" 形态钟点时间 (手动扫字节, 不引 regex 依赖)
fn has_clock_time(s: &str) -> bool {
    let b = s.as_bytes();
    let is_d = |c: u8| c.is_ascii_digit();
    for i in 0..b.len() {
        if is_d(b[i]) && i + 2 < b.len() && b[i + 1] == b':' && is_d(b[i + 2]) {
            return true;
        }
    }
    false
}

/// 整条 RAG 历史是否不许当教材: 对方消息或我方回复任一命中指纹即拒 ——
///   回复本身像人话没用, "行 收到 [咖啡]" 配着 "这图就是电脑版微信界面," 一起学,
///   LLM 学到的是"对着不存在的图确认收到"这个行为模式 (真机教材 id=121 原样)。
pub(crate) fn is_junk_rag_item(item: &HistoryItem) -> bool {
    textbook_junk_hit(&item.user_msg) || textbook_junk_hit(&item.bot_reply)
}

/// 单条 RAG 历史格式化（对齐 alpha9 PromptBuilder L72-77）
/// A3(老板 9/3 拍板 A+B): 删 "[来源:manual]" 标签 (机器味元信息, 客户视角无意义)
fn format_rag_item(idx: usize, item: &HistoryItem) -> String {    // v5.9.10 (老板 9/18 "AI 回复每一句都加一个表情"): RAG 历史示例是表情泛滥的**主要放大器**。
    //   真机数据: 400 条历史里 191 条回复带方括号表情 (46%), 且几乎全是 [咖啡]
    //   (老板本人在微信里的口头习惯) —— 每次给 LLM 的 3 条"教材"里常有 1~2 条带表情,
    //   LLM 照着学 → 条条带 [咖啡] (实测 117/400 = 29% 是"客户没带表情 AI 主动加")。
    //   提示词已经写了"默认不用/每 5~10 条最多 1 次"(9/15 专门改过措辞) 仍然压不住,
    //   因为**教材比指令更有说服力**。
    //   修: 喂给 LLM 的示例先把表情标记剥掉 (教材干净了, 没有坏榜样可学)。
    //   只剥"教材", 不动 history 存储原文 (老板自己在微信里的习惯不该被我们改写)。
    format!(
        "{}. 对方: {}\n   你当时回: {}\n",
        idx,
        strip_emoji_for_example(&item.user_msg),
        strip_emoji_for_example(&item.bot_reply)
    )
}

/// v5.9.10: 剥掉示例文本里的表情标记, 只用于喂 LLM 的教材。
///   **判据 = 表情白名单精确匹配**, 不用长度猜 (第一版按"方括号内 ≤8 字"猜,
///   被自己的单测抓住把正文 `[规格书.pdf]` 也剥了 —— 猜长度必然误伤)。
///   覆盖两种历史形态:
///     ① `[咖啡]` —— 老板在微信里自己打的 / 落盘原话的形态 (真机数据全是这种)
///     ② `[表情:咖啡]` —— 模型侧标记 (发送前已被 translate_with 转成 /咖啡)
///   刻意**不**剥 `/咖啡`: 那是合法的官方表情指令, 也可能是正文里的正常斜杠内容。
///   行内标记剥掉后按行收敛空白 (与 translate_with 同款约定), 避免留 " 好的" 这类残渣。
fn strip_emoji_for_example(text: &str) -> String {
    let out = strip_emoji_with(text, &crate::emoji_codes::load_whitelist());
    out.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// 纯函数版 (白名单作参数, 可单测): `[名字]` / `[表情:名字]` 且名字在白名单内 → 剥除。
fn strip_emoji_with(text: &str, whitelist: &[String]) -> String {
    let is_emoji_name = |n: &str| {
        let n = n.trim();
        !n.is_empty() && whitelist.iter().any(|w| w == n)
    };
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '[' {
            out.push(c);
            continue;
        }
        // 收集到 ']' 为止 (遇换行/超 12 字 = 不是标记 → 原样吐回, 绝不吞正文)
        let mut inner = String::new();
        let mut closed = false; // 是否真的读到了闭括号并消费掉
        while let Some(&nc) = chars.peek() {
            if nc == ']' {
                chars.next();
                closed = true;
                break;
            }
            if nc == '\n' || inner.chars().count() >= 12 {
                break;
            }
            inner.push(nc);
            chars.next();
        }
        // 支持 `[表情:名字]` 形态 (取冒号后的名字)
        let name = inner
            .strip_prefix("表情:")
            .or_else(|| inner.strip_prefix("表情："))
            .unwrap_or(&inner);
        if closed && is_emoji_name(name) {
            continue; // 白名单内的表情标记 → 剥掉
        }
        // 不是表情标记 → **逐字原样吐回**。⚠ 闭括号已被上面消费掉, 必须补回来,
        //   否则正文 `[规格书.pdf]` 会被吃成 `[规格书.pdf` (本测抓到的真 bug)。
        out.push('[');
        out.push_str(&inner);
        if closed {
            out.push(']');
        }
    }
    out
}

/// Phase 2 新版 prompt 构建（对齐 alpha9 PromptBuilder.BuildAsync L48-81）
/// 输入: persona (人设) + 用户消息 + KB 上下文 (InPrompt/None) + RAG 历史 + (可选) 联系人画像
/// 输出: (system_prompt, user_prompt)
/// A10(老板 9/2 14:42 拍板 "不直出KB"): Direct 已废, KB 一律走 InPrompt, 由 LLM 总结改写
/// v3.1 老板 8/28 拍"完整全部执行并检验": 加 profile 参数让 AI 越聊越懂客户
/// P13-D (老板 8/30 22:21 拍板): 加 metadata 参数让 LLM 知道该客户已交互多少次
/// 9/13 拟人记账 (老板拍板四件套): 加 ledger 参数 — 开口前先看账 + 记事规则恒进 system
///
/// A30 缓存友好排序(老板 9/3 拍板): system 只留**同一会话内稳定**的内容
///   (persona + 长期画像 + 台账 + 记事规则 — 只随记账低频变), 每轮都变的
///   KB 命中块 / 近况 metadata 全部挪进 user 段. 这样云端前缀缓存能吃
///   system + 旧 history 的完整公共前缀, 只有最后一条 user 是新 token.
///   (ai_call_media 之后追加的 style_rules/media_hint 也是"按联系人/按店铺恒定"
///    的低频段, 不破坏该前缀稳定性)
pub fn build_prompt_v2(
    persona: &str,
    user_msg: &str,
    kb_ctx: &KbContext,
    rag_items: &[HistoryItem],
    profile: Option<(&str, &str)>,  // v3.1: (ai_profile, user_profile) — 任一非空才注入
    metadata: Option<&ChatMetadata>, // P13-D: 今日/总交互次数 + 上次回复时间
    ledger: &[crate::profile::LedgerEntry], // 9/13: 客户事项台账 (寒暄轮传空 — 寒暄不推销)
    chat_title: &str, // v5.9.10: 按对话决定表情块是否注入 (老板拍板 A)
) -> (String, String) {
    // ── system: 人设 + (可选) 客户长期画像 — 会话内稳定段 ──
    let mut sys = String::from(persona);
    if let Some((ai_p, user_p)) = profile {
        // 画像防误导 (9/13 老板点名"是不是画像误导了"):
        //   画像刷新赶上话题高潮会把"关注X"当性格写进画像, 常驻 system = 持续邀请函
        //   (01:48 实锤"关注架子安装等实操问题"; 9/20 起自动生成已移除, 此处是最后防线)。
        //   修: 注入前按台账已办结话题剥相关分句 (确定性, 存量立即净化);
        //   生成端职责收窄只写性格偏好 (见 profile_generate_draft), 增量不再吃话题。
        let ai_clean = crate::profile::strip_closed_topics(ai_p, ledger);
        // v5.8.8 (9/13 P1-5 修复): 人工补充 (user_profile) 此前**原样注入** —— 只净化了
        //   "AI 总结"那一半, 手工填的"客户关注架子安装"照样常驻 system, 已办结话题继续穿帮。
        //   两半走同一条净化 (人工补充同样是人写的自由文本, 没有理由信任它)。
        let user_clean = crate::profile::strip_closed_topics(user_p, ledger);
        if !ai_clean.is_empty() || !user_clean.is_empty() {
            let mut profile_block = String::from("\n\n## 客户长期画像\n");
            if !ai_clean.is_empty() {
                profile_block.push_str(&format!("AI 总结: {}\n", ai_clean));
            }
            if !user_clean.is_empty() {
                profile_block.push_str(&format!("人工补充: {}\n", user_clean));
            }
            sys.push_str(&profile_block);
        }
    }
    // 客户手头的事 (9/13 拟人记账, 老板拍板修正): **只注进行中且未被冷却的条目** —
    //   已办结/冷却中的事项直接从提示词移除: 事情不存在了不需要提醒它不存在,
    //   "别提X"式的注入反而把话题字样带进 LLM 注意力 (别想大象效应)。
    //   历史条目仍留在台账数据里: 滤旧账 (reply_pipeline 3.1) 靠它掐断旧话术复活路径,
    //   画像页可查。寒暄轮跳过 (记事规则恒在, 不受影响)。
    //
    // v5.9.28 (老板 9/24 P1「半夜11点半了还在说吃饭」的直接根因):
    //   账本条目**没有时效** —— 一条 9/17 记的"吃饭"会以"进行中"永远注入。
    //   真机实锤: wechat_老婆.json 的 ledger 里 `吃饭/进行中/updated_at=9-17 15:06`,
    //   到 9/24 已卡 6.4 天, 期间**每一轮**都给 LLM 注入
    //     "## 客户手头的事 … - 吃饭"
    //   ⇒ AI 于是把"吃饭"当成长期待办, 深夜(23:00)还在追问"晚上吃什么/饭给你留着"。
    //   修: 超过 LEDGER_STALE_SECS 没更新的进行中条目**不再注入** (数据保留, 只是不进
    //   提示词) —— 一顿饭的事隔 12 小时就不该再当"手头的事"念叨。
    //   为什么是"不再注入"而不是"自动标记已办结": 自动改客户台账状态会污染画像页展示,
    //   而且旧话题哪天被重新提起时, 记事项自然会把 updated_at 刷新回来。
    if !ledger.is_empty() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let open: Vec<&crate::profile::LedgerEntry> = ledger
            .iter()
            .filter(|e| !e.is_closed() && !e.in_cooldown(now))
            .filter(|e| !crate::profile::is_ledger_stale(e, now))
            .collect();
        if !open.is_empty() {
            sys.push_str("\n\n## 客户手头的事 (心里有数就行, 对方没接话就不要反复追)\n");
            for e in open {
                sys.push_str(&format!("- {}\n", e.topic));
            }
        }
    }
    // 官方表情文字指令 (老板 9/11 拍板): 白名单=真机探测表 (data/emoji_whitelist.json),
    //   空 → 不注入 (功能整体关闭)。放 system 恒定段 — 探测表只随探测更新, 不逐轮变,
    //   不破坏 A30 "system 会话内恒定" 的前缀缓存不变量。
    // v5.9.10 (老板 9/18 拍板 A "用提示词管控概率"): 加**按对话**的概率闸 ——
    //   这段对话不在开放组时, 整个表情块一个字都不注入 (老板原话"压根不提表情这回事"),
    //   避免 LLM 看到"默认不用"反而惦记着用 (否定词对模型是弱约束)。
    //   同一段对话内恒定 → 不破坏 A30 前缀缓存 (chat_title 不变则判定结果不变)。
    let emoji_block = crate::emoji_codes::emoji_prompt_block_for_chat(chat_title);
    if !emoji_block.is_empty() {
        sys.push_str(&emoji_block);
    }
    // 记事规则 (9/13 拟人记账"回话即记账"): 无条件恒进 system — 寒暄轮恰恰是
    //   "对了装好了不需要了"这类办结确认的高发轮, 不能因寒暄路由漏记。
    //   客户看到的只有剥离后的正文 (reply_pipeline 步骤5.0), 记号正常对话不会出现。
    //   例子用中性事由, 避免具体业务词常驻 system。
    //   12-03 (参考叮当): 吸收云端 brain.js NOTE_RULE 的防过度记事两行 (补细节/改数字=不记事;
    //   ⟦记⟧绝不单独成回复) — 两端记事规则自此逐字节同步。
    sys.push_str("\n\n## 记事规则\n对方这条消息让某件事的状态变了 (新需求/推进/办结/取消/明确说不需要) 时, 回复最后一行单独输出一行:\n⟦记⟧事项|状态|对方原话\n状态只能写: 进行中/已办结/已拒绝\n例: 对方说\"我自己装好了，不需要了\" → 末行写 ⟦记⟧换灯泡|已办结|我自己装好了，不需要了\n对方只补细节/改数字=继续对话, 不记事; 其余任何情况都绝不输出⟦记⟧行, ⟦记⟧绝不单独成回复。\n");

    // v5.9.14 (老板 9/19 深夜实拍聊天图 + 训话"我问一句你回答一长串"): 短句回复硬约束 —
    //   拆气泡上限已收到 2 条 (reply_pace), 这里压**源头**: LLM 输出一段长文才会被拆,
    //   直接让它少说。恒定段不破坏 A30 前缀缓存。
    //   v5.9.27 (老板 9/22 令"合并提示词减 token"): 「说话的分寸」并入回复风格头 (brain.js 同步),
    //   此处不再单列。

    // ── user: 当轮消息 + KB 参考 + 近况 + RAG — 全部放尾部动态段 ──
    // A3(老板 9/3 拍板 A+B): 删 "用户:" 前缀与末尾 "回复:" 脚手架 (机器味补全提示),
    //   消息本身放最前即可; RAG 引导句改口语并明确 "学语气别照抄" 防复读
    let mut user = format!("{}\n", user_msg);
    // A30: KB 块挪入 user 段 (旧版拼在 system 尾, 每轮命中不同 → 前缀逐轮断裂)
    if kb_ctx.has_prompt_context() {
        user.push_str("\n\n");
        user.push_str(kb_ctx.prompt_block.as_deref().unwrap_or(""));
        user.push('\n');
    }
    // P13-D + A30: 近况 metadata 挪入 user 段 (today_count 每轮变, 放 system 必毁缓存)
    // A3(老板 9/3 拍板 A+B): 裸计数是遥测口吻 → 拟人判断提示
    if let Some(m) = metadata {
        if m.total_count > 0 || !m.last_reply_at.is_empty() {
            let mut meta_block = String::from("\n## 这个客户的近况\n");
            if m.today_count >= 3 {
                meta_block.push_str("- 对方今天已经来过好几条了, 别再来一遍开场白, 直接接话\n");
            }
            if m.total_count >= 10 {
                meta_block.push_str("- 这是熟客, 平时常来聊, 说话可以更随意些\n");
            } else if m.total_count > 0 {
                meta_block.push_str("- 之前零星聊过几句, 不算完全的生面孔\n");
            }
            if !m.last_reply_at.is_empty() {
                // 保留上次回复时间: 帮你判断隔了多久, 决定要不要寒暄一句
                meta_block.push_str(&format!("- 你上次回对方是在 {}\n", m.last_reply_at));
            }
            user.push_str(&meta_block);
        }
    }
    if !rag_items.is_empty() {
        // v5.9.13 教材内容洗白: 场景性碎片/OCR 占位/系统消息不入范文 (指纹见 textbook_junk_hit)。
        //   history 存储原文不动 (TextDiffer 还要拿它做 OCR diff), 只拦"喂给 LLM"这一口。
        let junk = rag_items.iter().filter(|it| is_junk_rag_item(it)).count();
        if junk > 0 {
            crate::runtime_log::warn(&format!(
                "[prompt] RAG 教材洗白: {} 条历史相似里 {} 条含场景性碎片/占位 (这图/时间戳叙述/系统消息), 剔除后喂 LLM",
                rag_items.len(),
                junk
            ));
        }
        let clean: Vec<&HistoryItem> = rag_items.iter().filter(|it| !is_junk_rag_item(it)).collect();
        if !clean.is_empty() {
            user.push_str("\n你之前处理过类似对话, 学语气, 别照抄句子:\n");
            for (i, item) in clean.iter().take(3).enumerate() {
                user.push_str(&format_rag_item(i + 1, item));
            }
        }
    }

    // v5.8.22 (老板 9/15: "深夜/吃饭时间/对方问几点了, 都需要读取电脑系统时间"):
    //   LLM 本身不知道几点 — 此前 prompt 里只有"上次回复时间"没有"现在"。
    //   注入本机当前时间块 (北京时间, 含日期/星期/时段提示) 进 **user 段尾部**:
    //   每轮都变, 绝不能进 system (A30: system 会话内恒定是前缀缓存不变量)。
    //
    // v5.9.7 (老板 9/17 晚 "同样的，只有客户聊到时间相关问题的时候，才提示时间？"):
    //   从"每轮都注入"改为**按需注入** —— 只有客户消息命中时间相关词时才给。
    //   命中的场景: 问几点 / 约时间 / 问日期星期 / 说"马上到""几点关门" / 提吃饭睡觉等。
    //   未命中 → 一个字都不加 (省 token, 也避免 LLM 在不相关话题里硬提时间)。
    if mentions_time(user_msg) {
        user.push_str(&local_time_block());
    }

    // v5.9.7 (老板 9/17 晚 "只有关键词命中有天气...才给它提示"):
    //   天气同样按需 —— 只有客户消息聊到天气时才注入 (闸在 weather.rs, 纯函数可单测)。
    //   查询失败/未配置/非 pro/未命中 → 静默不注入, AI 照常回复。
    if let Some(line) = crate::weather::realtime_context_line(user_msg) {
        user.push_str(&format!("\n{}\n", line));
    }

    // 2026-12-03: 连续反问冷却 — 上一条我方回复以问句收尾时, 本轮先给信息, 不许再拿问句勾着对方。
    //   小模型一旦形成"每轮反问收尾"的惯性, 对话就露机器味 (真人不会每句都问回来)。
    //   放 user 动态段尾部 (system 必须会话内恒定, 否则毁前缀缓存); chat_title 为空/无历史时零行为变化。
    //   云端对等实现: brain.js buildUser 读 b.history 末条 assistant (同一句, 两端逐字节一致)。
    if last_reply_asked(&crate::target::chat_id_for_round(chat_title)) {
        user.push_str("\n上轮你刚问过对方，这轮先直接接话给信息，不要再用问句结尾\n");
    }

    (sys, user)
}

/// v5.9.7 (老板 9/17 晚): 客户消息是否聊到"时间相关"话题 — 命中才注入时间块。
///   词表刻意收窄, 只要**真会用到钟点/日期**的表述 (问几点/问日期/早晚问候/深夜话题/上下班打烊)。
///   刻意不收的过宽词: "现在"("现在有货吗"是问库存)、"多久"、"今天"(太常见)。
///   宁少勿滥: 少注入只损失"AI 不知道几点", 乱注入会烧 token 且让 AI 在不相关话题里硬提时间。
pub fn mentions_time(msg: &str) -> bool {
    const TIME_HINT_WORDS: [&str; 25] = [
        "几点", "几号", "周几", "星期几", "礼拜几", "什么时候",
        "早上好", "上午好", "中午好", "下午好", "晚上好", "晚安", "早安",
        "熬夜", "这么晚", "半夜", "凌晨", "还没睡", "睡了", "起床", "早点休息",
        "下班", "上班", "打烊", "营业时间",
    ];
    TIME_HINT_WORDS.iter().any(|w| msg.contains(w))
}

/// v5.8.22: 本机当前时间块 (纯函数化便于单测; now_ms 作参数注入)。
///   输出形如:
///   "\n## 现在的时间 (你电脑上的真实时间, 涉及时间的话题以此为准)\n- 2026-09-15 星期一 23:47 (深夜)\n- 对方问\"几点了\"或约时间时, 直接用这个时间, 不要反问\n"
///   时段划分: 清晨5-8 上午8-12 中午12-14 下午14-18 傍晚18-19 晚上19-23 深夜23-5
///   星期用 chrono::Weekday 的中文映射 (Mon→星期一 …)。
fn local_time_block() -> String {
    local_time_block_at(chrono::Local::now())
}

fn local_time_block_at(now: chrono::DateTime<chrono::Local>) -> String {
    use chrono::{Datelike, Timelike};
    let weekday = match now.weekday() {
        chrono::Weekday::Mon => "星期一",
        chrono::Weekday::Tue => "星期二",
        chrono::Weekday::Wed => "星期三",
        chrono::Weekday::Thu => "星期四",
        chrono::Weekday::Fri => "星期五",
        chrono::Weekday::Sat => "星期六",
        chrono::Weekday::Sun => "星期日",
    };
    let h = now.hour();
    let period = match h {
        5..=7 => "清晨",
        8..=11 => "上午",
        12..=13 => "中午",
        14..=17 => "下午",
        18 => "傍晚",
        19..=22 => "晚上",
        _ => "深夜",
    };
    format!(
        "\n## 现在的时间 (你电脑上的真实时间, 涉及时间的话题以此为准)\n- {} {} ({})\n- 对方问\"几点了\"/约时间/提到吃饭或深夜时, 按这个时间自然回应\n",
        now.format("%Y-%m-%d %H:%M"),
        weekday,
        period
    )
}

// A10(老板 9/2 14:42 拍板 "不直出KB"): 删除 kb_mode_skips_llm — Direct 模式已废除,
//   所有 KB 命中 (score >= 0.35) 一律 InPrompt, prompt 注入由 LLM 总结回复

#[cfg(test)]
mod phase2_tests {
    use super::*;
    use crate::kb_context_builder::{KbContext, KbMode};
    use crate::kb_matcher::KbEntry;

    #[allow(dead_code)] // 9/16 发布体检: 遗留未引用代码, 发布后专项清理
    fn entry(id: i64, q: &str, a: &str, kw: &str) -> KbEntry {
        KbEntry {
            id,
            question: q.to_string(),
            answer: a.to_string(),
            keywords: kw.to_string(),
            hit_count: 0,
            ref_text: String::new(),
            stamped: false,
            kb_source_ref: String::new(),
            scope: "shared".to_string(),
        }
    }

    #[test]
    fn time_hint_gated_by_keywords() {
        // v5.9.7 (老板 9/17 晚 "只有客户聊到时间相关问题才提示时间"): 闸的正确性
        // 命中: 真在问时间/聊时段
        assert!(mentions_time("现在几点了"));
        assert!(mentions_time("今天几号"));
        assert!(mentions_time("你们几点下班"));
        assert!(mentions_time("这么晚还没休息呀"));
        assert!(mentions_time("早上好"));
        assert!(mentions_time("大概什么时候到"));
        assert!(mentions_time("周末营业时间几点到几点"));
        // 不命中: 电商高频语一个都不许误伤
        assert!(!mentions_time("这个多少钱"), "问价格不含时间");
        assert!(!mentions_time("多久能发货"), "发货时效归KB管, 不需要钟点");
        assert!(!mentions_time("现在有货吗"), "'现在'太宽, 不收");
        assert!(!mentions_time("我要退货"), "普通售后零命中");
        assert!(!mentions_time(""), "空串零命中");
    }

    #[test]
    fn test_local_time_block_shape() {
        // v5.8.22 (老板 9/15: 深夜/吃饭/问几点 都要真实钟点): 时间块格式钉死
        let dt = chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 9, 15, 23, 47, 0).unwrap();
        let b = local_time_block_at(dt);
        assert!(b.contains("2026-09-15"), "日期: {}", b);
        assert!(b.contains("星期"), "星期必须注入: {}", b);
        assert!(b.contains("23:47"));
        assert!(b.contains("深夜"), "23 点必须判深夜: {}", b);
        assert!(b.contains("以此为准"), "必须声明这是真实时间基准");
    }

    #[test]
    fn test_local_time_block_periods() {
        // 时段边界: 5=清晨 8=上午 12=中午 14=下午 18=傍晚 19=晚上 0/3=深夜
        let cases = [(5, "清晨"), (8, "上午"), (12, "中午"), (14, "下午"), (18, "傍晚"), (19, "晚上"), (0, "深夜"), (3, "深夜")];
        for (h, p) in cases {
            let dt = chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 9, 15, h, 0, 0).unwrap();
            let b = local_time_block_at(dt);
            assert!(b.contains(p), "{} 点应为{}: {}", h, p, b);
        }
    }

    #[test]
    fn test_prompt_v2_injects_time_in_user_segment() {
        // v5.9.7 (老板 9/17 晚): 时间块改为**按需注入** — 只有客户聊到时间才给。
        //   本测试钉死两条: ①命中时间词 → 时间块在 user 段 (绝不在 system, 保 A30 前缀缓存);
        //   ②不命中 → 一个字都不加 (省 token)。
        let kb_ctx = KbContext::empty();
        let (sys, user) = build_prompt_v2("你是小助手", "现在几点了", &kb_ctx, &[], None, None, &[], "测试会话");
        assert!(user.contains("现在的时间"), "命中时间词时 user 段必须有时间块: {}", user);
        assert!(!sys.contains("现在的时间"), "system 段绝不允许出现逐轮变的时间块 (毁前缀缓存)");

        let (_, user2) = build_prompt_v2("你是小助手", "这个多少钱", &kb_ctx, &[], None, None, &[], "测试会话");
        assert!(!user2.contains("现在的时间"), "没聊时间就一个字都不加: {}", user2);
    }

    #[test]
    fn test_build_prompt_v2_no_kb_no_rag() {
        // A3(老板 9/3): 断言按新格式 —— 无 "用户:" 前缀、无末尾 "回复:" 脚手架
        // 9/13 记事规则恒进 system (寒暄轮也要记账) → system 以 persona 开头 + 恒定规则尾
        let kb_ctx = KbContext::empty();
        let (sys, user) = build_prompt_v2("你是小助手", "你好", &kb_ctx, &[], None, None, &[], "测试会话");
        assert!(sys.starts_with("你是小助手"));
        assert!(sys.contains("记事规则"), "记事规则必须恒在 (寒暄轮办结确认高发)");
        assert!(!sys.contains("客户事项台账"), "空台账不注入台账块");
        assert!(user.starts_with("你好"));
        assert!(!user.contains("用户:"));
        assert!(!user.contains("回复:"));
        assert!(!user.contains("你之前处理过"));
    }

    #[test]
    fn test_build_prompt_v2_with_kb_in_prompt() {
        // A30(老板 9/3 拍板): KB 块挪 user 段 — system 只留稳定段吃前缀缓存
        let mut kb_ctx = KbContext::empty();
        kb_ctx.mode = KbMode::InPrompt;
        kb_ctx.prompt_block = Some("知识库参考:\n1. Q: 价格\n   参考回答: 99元".to_string());
        let (sys, user) = build_prompt_v2("你是小助手", "多少钱", &kb_ctx, &[], None, None, &[], "测试会话");
        assert!(!sys.contains("知识库参考"), "A30: KB 块不得再进 system");
        assert!(user.contains("知识库参考"));
        assert!(user.contains("99元"));
    }

    #[test]
    fn test_build_prompt_v2_with_rag() {
        let kb_ctx = KbContext::empty();
        let rag = vec![HistoryItem {
            id: 1,
            user_msg: "发货时间?".to_string(),
            bot_reply: "3天内".to_string(),
            source: "manual".to_string(),
            created_at: "2026-08-25T00:00:00Z".to_string(),
        }];
        let (_, user) = build_prompt_v2("你是小助手", "什么时候发货", &kb_ctx, &rag, None, None, &[], "测试会话");
        assert!(user.contains("你之前处理过类似对话"));
        assert!(user.contains("发货时间"));
        assert!(user.contains("3天内"));
        // A3(老板 9/3): [来源:manual] 机器味标签已删, 反向断言防回归
        assert!(!user.contains("来源:"));
    }

    #[test]
    fn test_rag_examples_strip_emoji_marks() {
        // v5.9.10 (老板 9/18 "AI 回复每一句都加一个表情"): RAG 示例是表情泛滥的主要放大器。
        //   真机数据 400 条历史里 191 条回复带 [咖啡] 之类的方括号标记 (46%), 3 条教材常有 1~2 条带,
        //   LLM 照着学 → 条条带表情。修法: 教材洗白 (只剥标记, 不动 history 存储原文)。
        //   ⚠ 这里直接测纯函数 (显式白名单), 不依赖运行环境有没有落盘 emoji_whitelist.json ——
        //     否则测试结果会随安装位的文件状态漂移 (CI/干净仓库上是空表 → 断言必挂)。
        let wl: Vec<String> = ["咖啡", "微笑"].iter().map(|s| s.to_string()).collect();
        let cleaned = strip_emoji_with("行 有啥问题随时喊我 [咖啡]", &wl);
        assert!(cleaned.contains("行 有啥问题随时喊我"), "正文必须保留");
        assert!(!cleaned.contains("[咖啡]"), "教材里不得留表情标记: {}", cleaned);
        let cleaned_user = strip_emoji_with("行 可以测了 [咖啡]", &wl);
        assert!(cleaned_user.contains("行 可以测了"));
        assert!(!cleaned_user.contains("[咖啡]"));
    }

    #[test]
    fn test_textbook_junk_hit_real_samples() {
        // v5.9.13 (老板 9/19 令「全部修复」): 9/19 19:1x 真机教材池原样样本 —
        //   两台 AI 互聊互相学习, 场景性碎片当范文 → LLM 照句式现编时间戳复读。
        //   全部来自 kb_suggestions.json 实际条目, 不许再进教材。
        for junk in [
            "这图19:13是电脑版微信界面,",
            "说明软件在本地电脑正常运行没抽风。这图19:14是电脑版微信界面",
            "这图就是电脑版微信界面,",
            "的测试图,这图里15:05显示\"消息为人工\",说明软件识别到这是您发",
            "这图19:16显示软件正在检查更新版本,",
            "转文字\"9\"",
            "转文字”5\"",
            "\"王某\"撤回了一条消息\n[配图]",
            "对方已取消",
            "你又想咋滴？\n[配图]",
        ] {
            assert!(textbook_junk_hit(junk), "必须判为垃圾教材: {}", junk);
        }
        // 正常话不许误伤 (客户真话里带时间/带"图"字都不能拦)
        for ok in [
            "成 等它更完就行",
            "我 19:13 到店, 你直接来就行",
            "价格表下午发你",
            "咱看下装架子的地址时间和型号呗",
            "行 那咱再试下",
        ] {
            assert!(!textbook_junk_hit(ok), "正常话被误伤: {}", ok);
        }
    }

    #[test]
    fn test_junk_rag_item_rejects_whole_pair() {
        // 回复本身像人话没用: 配着"这图…"的问题一起学 = 学会"对着不存在的图确认收到"
        //   (真机教材 id=121: q="这图就是电脑版微信界面," a="行 收到 [咖啡]")
        let junk_pair = HistoryItem {
            id: 121,
            user_msg: "这图就是电脑版微信界面,".to_string(),
            bot_reply: "行 收到 [咖啡]".to_string(),
            source: "auto".to_string(),
            created_at: String::new(),
        };
        assert!(is_junk_rag_item(&junk_pair));
        let clean_pair = HistoryItem {
            id: 122,
            user_msg: "多少钱包邮".to_string(),
            bot_reply: "两件起包邮哈".to_string(),
            source: "auto".to_string(),
            created_at: String::new(),
        };
        assert!(!is_junk_rag_item(&clean_pair));
    }

    #[test]
    fn test_rag_prompt_block_has_no_emoji_marks() {
        // 端到端形态: 走 build_prompt_v2, 确认教材块里不出现表情标记。
        //   用白名单内的表情 (微笑) 造数据; 若运行环境白名单为空, 本测退化为"不剥但也不报错",
        //   故断言改为"若白名单有效则必须剥净", 避免依赖环境。
        let kb_ctx = KbContext::empty();
        let rag = vec![HistoryItem {
            id: 1,
            user_msg: "行 可以测了 [微笑]".to_string(),
            bot_reply: "行 有啥问题随时喊我 [微笑]".to_string(),
            source: "auto".to_string(),
            created_at: "2026-09-18T00:00:00Z".to_string(),
        }];
        let (_, user) = build_prompt_v2("你是小助手", "可以测了吗", &kb_ctx, &rag, None, None, &[], "测试会话");
        assert!(user.contains("你之前处理过类似对话"), "RAG 块本身仍要在");
        assert!(user.contains("行 可以测了"), "正文必须保留");
        if crate::emoji_codes::load_whitelist().iter().any(|w| w == "微笑") {
            assert!(
                !user.contains("[微笑]"),
                "白名单有效时教材必须洗白 (否则 LLM 照学 → 条条带): {}",
                user
            );
        }
    }

    #[test]
    fn test_strip_emoji_for_example_keeps_real_brackets() {
        // 判据 = 表情白名单精确匹配。第一版按"方括号内 ≤8 字"猜长度, 被本测抓住
        //   把正文 `[规格书.pdf]` 也剥了 —— 猜长度必然误伤, 必须查白名单。
        let wl: Vec<String> = ["微笑", "咖啡", "呲牙"].iter().map(|s| s.to_string()).collect();
        // 白名单内 → 剥
        assert_eq!(strip_emoji_with("好的 [微笑]", &wl), "好的 ");
        assert_eq!(strip_emoji_with("行 [咖啡] 记住了", &wl), "行  记住了");
        // 模型侧标记形态也剥
        assert_eq!(strip_emoji_with("行 [表情:咖啡]", &wl), "行 ");
        // 白名单外 → 原样保留 (正文方括号内容不得误伤)
        assert_eq!(
            strip_emoji_with("这个 [规格书.pdf] 发你", &wl),
            "这个 [规格书.pdf] 发你",
            "表外方括号属正文, 绝不能剥"
        );
        assert_eq!(strip_emoji_with("备注 [重要] 别忘", &wl), "备注 [重要] 别忘");
        // 未闭合的 [ 原样保留 (不能吞正文)
        assert_eq!(strip_emoji_with("价格是 [待定", &wl), "价格是 [待定");
        assert_eq!(strip_emoji_with("纯文字没有表情", &wl), "纯文字没有表情");
    }

    #[test]
    fn test_build_prompt_v2_with_profile() {
        // v3.1: 联系人画像注入验证
        let kb_ctx = KbContext::empty();
        let (sys, _) = build_prompt_v2(
            "你是小助手",
            "在吗",
            &kb_ctx,
            &[],
            Some(("客户关注产品外观", "已下单未付款")),
            None,
            &[],
            "测试会话",
        );
        assert!(sys.contains("客户长期画像"));
        assert!(sys.contains("AI 总结: 客户关注产品外观"));
        assert!(sys.contains("人工补充: 已下单未付款"));
    }

    #[test]
    fn test_build_prompt_v2_profile_sanitized_against_closed_topics() {
        // 9/13 老板点名"画像误导": 画像文本含已办结话题 → 注入前剥除 (存量净化)
        let kb_ctx = KbContext::empty();
        let ledger = vec![crate::profile::LedgerEntry {
            topic: "装架子".to_string(),
            status: crate::profile::LEDGER_DONE.to_string(),
            note: String::new(),
            updated_at: 1,
            cooldown_until: 0,
        }];
        let (sys, _) = build_prompt_v2(
            "你是小助手",
            "在吗",
            &kb_ctx,
            &[],
            Some(("熟客，关注架子安装等实操问题，喜欢表情包互动。", "")),
            None,
            &ledger,
            "测试会话",
        );
        assert!(!sys.contains("架子"), "画像中已办结话题必须剥除");
        assert!(sys.contains("表情包"), "无关画像内容保留");
        assert!(sys.contains("客户长期画像"), "净化后非空画像仍注入");
    }

    #[test]
    fn test_build_prompt_v2_with_metadata() {
        // A30(老板 9/3 拍板): 近况块挪 user 段 (today_count 每轮变, 放 system 毁前缀缓存)
        let kb_ctx = KbContext::empty();
        let m = ChatMetadata {
            today_count: 3,
            total_count: 12,
            last_reply_at: "2026-08-30T10:00:00Z".to_string(),
        };
        let (sys, user) = build_prompt_v2("你是小助手", "在吗", &kb_ctx, &[], None, Some(&m), &[], "测试会话");
        assert!(!sys.contains("这个客户的近况"), "A30: 近况块不得再进 system");
        // A3(老板 9/3): 遥测数字行改拟人提示; today_count=3 → 别重复开场白; total=12 → 熟客
        assert!(user.contains("这个客户的近况"));
        assert!(user.contains("今天已经来过好几条"));
        assert!(user.contains("这是熟客"));
        assert!(user.contains("你上次回对方是在 2026-08-30T10:00:00Z"));
        assert!(!user.contains("历史总交互"));
    }

    #[test]
    fn test_kb_high_score_no_longer_direct() {
        // A10(老板 9/2 14:42): 高分命中不再 Direct, 一律 InPrompt 拼 prompt
        let mut kb_ctx = KbContext::empty();
        kb_ctx.mode = KbMode::InPrompt;
        kb_ctx.prompt_block = Some("知识库参考: 99元".to_string());
        assert!(kb_ctx.has_prompt_context());
    }

    #[test]
    fn test_build_prompt_v2_ledger_injects_only_open_items() {
        // 9/13 老板拍板: 已办结/冷却中的事项直接从提示词移除 —
        //   不提醒"它不存在" ("别提X"反而把话题字样带进注意力); 只注进行中条目
        // 9/24: 时间戳必须用当前时刻 —— 本测只验"状态"这一个轴;
        //   时效轴由 profile::ledger_stale_gate_bounds_topic_age 单独负责,
        //   这里给 updated_at=1 会让三条全判过期, 把状态断言一起带塌。
        let now = now_unix();
        let kb_ctx = KbContext::empty();
        let ledger = vec![
            crate::profile::LedgerEntry {
                topic: "架子安装".to_string(),
                status: crate::profile::LEDGER_DONE.to_string(),
                note: "我自己装好了".to_string(),
                updated_at: now,
                cooldown_until: 0,
            },
            crate::profile::LedgerEntry {
                topic: "约师傅".to_string(),
                status: crate::profile::LEDGER_ACTIVE.to_string(),
                note: String::new(),
                updated_at: now,
                cooldown_until: i64::MAX, // 冷却中 → 同样不注
            },
            crate::profile::LedgerEntry {
                topic: "换纱窗".to_string(),
                status: crate::profile::LEDGER_ACTIVE.to_string(),
                note: String::new(),
                updated_at: now,
                cooldown_until: 0,
            },
            crate::profile::LedgerEntry {
                topic: "吃饭".to_string(),
                status: crate::profile::LEDGER_ACTIVE.to_string(),
                note: String::new(),
                updated_at: now - crate::profile::LEDGER_STALE_SECS - 60, // 卡了 12h+ → 不注
                cooldown_until: 0,
            },
        ];
        let (sys, _) = build_prompt_v2("你是小助手", "在吗", &kb_ctx, &[], None, None, &ledger, "测试会话");
        assert!(sys.contains("换纱窗"), "进行中事项应注入 (可自然跟进)");
        assert!(!sys.contains("架子安装"), "已办结事项必须从提示词整个移除");
        assert!(!sys.contains("约师傅"), "冷却中事项同样移除 (先放下 = 不让它知道)");
        assert!(
            !sys.contains("吃饭"),
            "超过时效的进行中条目必须不注入 — 半夜追问吃饭的根因"
        );
        assert!(!sys.contains("绝对不要主动再提"), "禁止式注入已废 (别想大象)");
        assert!(!sys.contains("先放下别提"));
        // 记事规则恒在 (寒暄轮也要记账), 且例子不含真实业务词
        assert!(sys.contains("记事规则"));
        assert!(!sys.contains("架子安装"));
    }

    #[test]
    fn test_kb_inprompt_has_block() {
        let mut kb_ctx = KbContext::empty();
        kb_ctx.mode = KbMode::InPrompt;
        kb_ctx.prompt_block = Some("block".to_string());
        assert!(kb_ctx.has_prompt_context());
    }

    #[test]
    fn test_kb_none_mode() {
        let kb_ctx = KbContext::empty();
        assert_eq!(kb_ctx.mode, KbMode::None);
        assert!(!kb_ctx.has_prompt_context());
    }

    // v5.38 (老板 9/9 拍板): 称谓硬约束 — system 注入必须禁"亲"/"您"/"您好"前缀
    //   soak R6 30 条样本里 3 条违反, 全是 LLM 默认中文客服腔
    //   修法: inject_style_rules 内追加 4 行硬约束 (禁亲/亲爱的/家人们/您/您好/请问您/老板自指)
    //   单测 = 把 inject_style_rules 拼到 system 后, 断言禁词全在系统段中
    #[test]
    fn test_v538_inject_style_rules_bans_ai_honorifics() {
        let mut s = String::new();
        super::inject_style_rules(&mut s, "test_chat_id");
        // 禁词必须出现在 system 段 (LLM 看到的硬约束)
        assert!(s.contains("亲"), "禁词段必须存在 '亲' (注入层)");
        assert!(s.contains("您"), "禁词段必须存在 '您' (注入层)");
        assert!(s.contains("您好"), "禁词段必须存在 '您好' (注入层)");
        // 反例必须明确给出 (LLM 看得到好/差对比)
        assert!(s.contains("咱"), "好例必须含 '咱' (正向引导)");
        assert!(s.contains("差="), "差例必须存在");
    }

    #[test]
    fn test_v538_banned_honorifics_completeness() {
        // 防止后续 PR 漏禁某个变体
        let mut s = String::new();
        super::inject_style_rules(&mut s, "test_chat_id");
        let banned = ["亲", "亲爱的", "家人们", "您", "您好", "请问您"];
        for word in banned {
            assert!(
                s.contains(word),
                "v5.38 称谓硬约束漏禁: '{}' 不在 system 注入中",
                word
            );
        }
    }

    // v5.9.22 (老板 9/22 拍板"上, 另外哈少用"): 风格规则换代守卫 —
    //   v5.9.27 减法后 (老板 9/23 "过度提示词限制智力"): 6 行只留事故硬约束/产品机制/一条正例;
    //   语气配额/开头轮换/两步走/推进节拍/禁客服腔收尾/不复述 等微管理必须已删。
    #[test]
    fn test_v5922_style_rules_sync() {
        let mut s = String::new();
        super::inject_style_rules(&mut s, "test_chat_id");
        for need in ["像真人微信打字", "严禁 亲/亲爱的/您/您好/请问您", "哈 少用", "连发几条合并理解只回一条", "对方发图就按图里的内容回", "只按资料和知识库讲", "[NEED_BOSS]", "别照抄老答案", "对方用什么语言就用什么回", "别揪着一个点不放"] {
            assert!(s.contains(need), "v5.9.27 风格硬约束缺段: '{}'", need);
        }
        // v5.9.27 减法: 这些微管理规则必须已删 (过度提示词=稀释智力)
        for gone in ["语气词是调味料", "开头别每条一样", "两步走", "推进对话", "禁客服腔收尾", "不复述确认对方的话", "能短则短", "语言跟随", "称谓硬约束", "寒暄别老"] {
            assert!(!s.contains(gone), "v5.9.27 应删的微管理规则残留: '{}'", gone);
        }
        // v5.9.26 (老板 9/22 "瞎编不存在的功能"): "给个真实案例"会诱导编造, 必须已清
        assert!(!s.contains("给个真实案例"), "v5.9.26 诱导编造的措辞残留");
        // v5.9.26 (三遍审查): 模板里不许再有会给客户看的 markdown 星号 / 教"您"的例句
        assert!(!s.contains("**"), "v5.9.26 markdown 星号残留 (会教模型发给客户)");
        assert!(!s.contains("这就发您"), "v5.9.26 素材示例仍教'您' (与称谓硬约束打架)");
        // v5.9.24b/c: 内部注记与诱导措辞必须清干净 (省 token + 防骚扰)
        assert!(!s.contains("别原样重复上一遍的说法"), "v5.9.22 旧禁令体残留");
        assert!(!s.contains("张女士 3 条同款回复实证"), "v5.9.24b 内部注记残留 (模型不需要史前事故注脚)");
        assert!(!s.contains("试用|发资料"), "v5.9.24c 推进动作含'发资料'会诱导误发 (9/22 回归实锤)");
        // 旧好例句带哈/带您 → 必须已清 (差例里的 您 是反例, 应当保留)
        assert!(!s.contains("看下哈"), "旧例句 '看下哈' 残留");
        assert!(!s.contains("咱看下哈"), "旧例句 '咱看下哈' 残留");
        assert!(!s.contains("价格表发您啦"), "旧例句 '价格表发您啦' 残留");
    }
}
