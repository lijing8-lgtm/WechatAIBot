// A13(老板 9/2 拍板 A): 行业 KB 套包加载器
// 设计: base_common 常驻 + 同时只激活一个行业包 (单套包激活)
// 链路: boot() 启动恢复 → load_base() 常驻 → apply(industry) 激活行业包
//       → kb.rs kb_entries_snapshot() 挂载 (行业包在 base 包之前, 稳定排序插入序即同分优先级)
// persona 联动: 行业包 persona 非 null → upsert persona.json + 设 active + 刷新 AI_CLIENT 缓存
// 注意: kb_search_unified 是死代码, 本模块不接入; 任何失败返回 Err(String), 不 panic
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::ai::PersonaPreset;
use crate::kb::KbEntry;

/// 套包 JSON 文件结构 (data/packs/base_common.json / industry_*.json)
/// pack_version/updated_at/created_at/priority 均为数字 (i64/i32), entries 与 kb.rs KbEntry 完全兼容
/// 条目里的 locked 等未知字段由 serde 默认忽略
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct IndustryPackFile {
    pub pack_version: i64,
    pub industry: String,
    pub name: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub persona: Option<PersonaPreset>,
    #[serde(default)]
    pub entries: Vec<KbEntry>,
}

/// 激活状态文件 data/pack_state.json
/// A19(老板 9/3 拍板 方案卡模型): 人设是方案的属性 —
///   persona_overrides: {industry -> preset_id} 覆盖包内置人设 (跟包走);
///   generic_persona: 通用基础方案的人设 (null=weike_ai)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PackState {
    #[serde(default)]
    active: Option<String>,
    #[serde(default)]
    persona_overrides: std::collections::HashMap<String, String>,
    #[serde(default)]
    generic_persona: Option<String>,
}

/// 套包元信息 (前端"套包中心"列表用, 契约类型)
#[derive(Clone, Debug, Serialize)]
pub struct PackMeta {
    pub industry: String,
    pub name: String,
    pub description: String,
    pub entry_count: usize,
    /// v5.9.92: 该套包挂载的业务知识库条目数 (老板 12-10 拍板 A 套包 = A 人设 + A 业务知识库)
    #[serde(default)]
    pub business_entry_count: usize,
    pub has_persona: bool,
    pub persona_id: Option<String>,   // A19: 包内置人设 id (无则 None)
    pub persona_name: Option<String>, // A19: 包内置人设名
    pub persona_examples: Vec<PersonaExample>, // v5.6.0 (9/6 老板反馈): 对话示例 (3 条精选 Q+A) 替代空描述
    pub active: bool,
}

/// 精选对话示例 (v5.6.0): 方案卡/资料页"看人设"用
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PersonaExample {
    pub scene: String, // 场景标签 (如 "议价底线" "破损兜底")
    pub q: String,      // 客户问题
    pub a: String,      // AI 回答
}

// ====== 内存容器 (参照 kb.rs:60 写法) ======

/// base_common 常驻条目 (启动加载, 常驻不卸)
static KB_PACK_BASE: once_cell::sync::Lazy<RwLock<Vec<KbEntry>>> =
    once_cell::sync::Lazy::new(|| RwLock::new(Vec::new()));

/// 当前激活行业包条目
static KB_PACK_ACTIVE: once_cell::sync::Lazy<RwLock<Vec<KbEntry>>> =
    once_cell::sync::Lazy::new(|| RwLock::new(Vec::new()));

/// 当前激活 industry 代号
static ACTIVE_PACK_INDUSTRY: once_cell::sync::Lazy<RwLock<Option<String>>> =
    once_cell::sync::Lazy::new(|| RwLock::new(None));

// ====== 路径 ======

/// 套包目录: exe 同级 data/packs/
pub fn packs_dir() -> std::path::PathBuf {
    crate::screenshot::data_path("packs")
}

fn state_path() -> std::path::PathBuf {
    crate::screenshot::data_path("pack_state.json")
}

// ====== 12-01 安全审计: 语料落盘加密 (DPAPI) ======
//   云端下发的商业语料是公司资产, 明文字段 (q/a/keywords) 落在客户机 data/packs/*.json
//   等于谁拿到目录谁能拷走整套话术。规则:
//     - 新版写盘一律写密文 <name>.json.dpapi (DPAPI 按当前用户加密, 拷机拷走都解不开);
//     - 读盘密文优先, 回退明文 (出厂随包的 industry_weikeai.json 与老客户存量仍能读);
//     - 密文写入成功后删掉同名明文, 防旧明文长期滞留。

/// 密文路径: industry_x.json → industry_x.json.dpapi
fn enc_path(path: &std::path::Path) -> std::path::PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    path.with_file_name(format!("{}.dpapi", name))
}

/// 包文件是否存在 (密文或旧明文任一)
pub(crate) fn pack_file_exists(path: &std::path::Path) -> bool {
    path.is_file() || enc_path(path).is_file()
}

/// 取 pack_version (纯函数): 包内数值版本, 用于"密文 vs 明文"新旧比较; 解析不了按 0。
fn pack_version_of(text: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|v| v.get("pack_version").and_then(|x| x.as_u64()))
        .unwrap_or(0)
}

/// 读包文本: 密文优先 → 明文回退; 两者都在时取 pack_version 更高的那份
/// (升级安装会重新铺出出厂明文包, 而云端密文可能更新 —— 取新的才不会回退语料)。
pub(crate) fn read_pack_text(path: &std::path::Path) -> Result<String, String> {
    let enc = enc_path(path);
    let secured: Option<String> = if enc.is_file() {
        match std::fs::read_to_string(&enc) {
            Ok(stored) => {
                let plain = crate::auth::dpapi_unprotect(&stored);
                if plain.is_empty() {
                    crate::runtime_log::warn(&format!(
                        "[pack] {} 解密失败 (换机/换账号?), 回退明文",
                        enc.display()
                    ));
                    None
                } else {
                    Some(plain)
                }
            }
            Err(e) => {
                crate::runtime_log::warn(&format!("[pack] 读取密文失败 {}: {}", enc.display(), e));
                None
            }
        }
    } else {
        None
    };
    let plain_file = std::fs::read_to_string(path).ok();
    match (secured, plain_file) {
        (Some(a), Some(b)) => {
            if pack_version_of(&b) > pack_version_of(&a) {
                crate::runtime_log::warn(&format!(
                    "[pack] 明文包版本({})高于云端密文({}), 采用明文: {}",
                    pack_version_of(&b),
                    pack_version_of(&a),
                    path.display()
                ));
                Ok(b)
            } else {
                Ok(a)
            }
        }
        (Some(a), None) => Ok(a),
        (None, Some(b)) => Ok(b),
        (None, None) => Err(format!("read {}: 文件不存在", path.display())),
    }
}

/// 写包文本: DPAPI 加密 (auth::dpapi_protect 产出 "dpapi:<b64>") 为唯一事实源, 成功后删明文。
///   加密失败 → 返回 Err (宁可不写, 也不把商业语料明文落盘)。
pub(crate) fn write_pack_text(path: &std::path::Path, plain: &str) -> Result<(), String> {
    let enc = enc_path(path);
    let stored = crate::auth::dpapi_protect(plain);
    if stored.is_empty() {
        return Err("语料加密失败, 已放弃写入 (不落明文)".to_string());
    }
    crate::atomic_write::write_atomic(&enc, stored.as_bytes())
        .map_err(|e| format!("write {}: {}", enc.display(), e))?;
    if path.is_file() {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

// ====== 纯逻辑 (无 IO, 供单测) ======

/// industry 代号校验: 只允许 ^[a-z0-9_]{2,20}$ (防路径穿越)
/// v5.9.23 (9/22): 放开 ASCII 数字 — 出厂包 industry_b2b 的代号 "b2b" 带数字,
///   旧规则 [a-z_] 从上线起就判它非法: 云端语料落盘被拒 (runtime.log 实锤
///   "语料包 industry_b2b 落盘失败: 非法语料包 key"), 且 metas_from_dir/boot 同闸
///   把该包整只屏蔽 (6/7 包生效)。数字不构成路径穿越 (无 ./\\), 放开是安全的。
pub(crate) fn industry_valid(s: &str) -> bool {
    (2..=20).contains(&s.chars().count())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// v5.7.1 纯函数 (供单测): 预置扫描的文件名过滤 (跳过 .bak_a26/.kwbak 等残留)
pub(crate) fn is_industry_pack_file_name(name: &str) -> bool {
    name.starts_with("industry_") && name.ends_with(".json")
}

/// 2026-12-03 (老板令「微客AI·销售方案不要了」): 已下线套包代号。
///   老客户机上的 industry_weikeai.json(.dpapi) **不删文件**，只在三层拒绝：
///   ① 列表扫描(metas_from_dir)不再出现；② 激活(apply)直接拒；③ 云端语料(ingest)落不了盘。
///   boot 若发现 pack_state.active 指向它 → 回落通用基础方案。文件留着可随时恢复。
const DEPRECATED_INDUSTRIES: [&str; 1] = ["weikeai"];

pub(crate) fn is_deprecated_industry(ind: &str) -> bool {
    DEPRECATED_INDUSTRIES.contains(&ind)
}

/// 纯解析: JSON 文本 → IndustryPackFile
pub(crate) fn parse_pack(text: &str) -> Result<IndustryPackFile, String> {
    serde_json::from_str(text).map_err(|e| format!("parse pack json: {}", e))
}

fn meta_of(pack: &IndustryPackFile, active: Option<&str>) -> PackMeta {
    // examples 是 #[serde(default)] Vec, 不是 Option. 直接以空 Vec 兜底
    let examples: Vec<PersonaExample> = pack.persona.as_ref()
        .map(|p| p.examples.iter().map(|e| PersonaExample {
            scene: e.scene.clone(),
            q: e.q.clone(),
            a: e.a.clone(),
        }).collect())
        .unwrap_or_default();
    PackMeta {
        industry: pack.industry.clone(),
        name: pack.name.clone(),
        description: pack.description.clone(),
        entry_count: pack.entries.len(),
        business_entry_count: crate::kb::business_count(&pack.industry),
        has_persona: pack.persona.is_some(),
        persona_id: pack.persona.as_ref().map(|p| p.id.clone()),
        persona_name: pack.persona.as_ref().map(|p| p.name.clone()),
        persona_examples: examples,
        active: active == Some(pack.industry.as_str()),
    }
}

/// 扫描指定目录下的 industry_*.json (排除 base_common / .kwbak), 单文件解析失败跳过不炸整表
fn metas_from_dir(dir: &std::path::Path, active: Option<&str>) -> Vec<PackMeta> {
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for entry in rd.flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        // 只收 industry_<代号>.json (或其密文 industry_<代号>.json.dpapi);
        //   base_common / *.kwbak / *.tmp 天然排除
        let ind = if let Some(rest) = fname.strip_suffix(".json.dpapi") {
            rest.strip_prefix("industry_")
        } else if let Some(rest) = fname.strip_suffix(".json") {
            rest.strip_prefix("industry_")
        } else {
            None
        };
        let Some(ind) = ind else { continue };
        if !industry_valid(ind) || is_deprecated_industry(ind) || !seen.insert(ind.to_string()) {
            continue;
        }
        let text = match read_pack_text(&entry.path()) {
            Ok(t) => t,
            Err(e) => {
                crate::runtime_log::warn(&format!("[pack] 读取失败跳过 {}: {}", fname, e));
                continue;
            }
        };
        // 密文优先: 同一代号先遇到 .json.dpapi 才保留 (read_dir 顺序不定 → 显式重建路径再读一次密文)
        let text = {
            let canonical = dir.join(format!("industry_{}.json", ind));
            read_pack_text(&canonical).unwrap_or(text)
        };
        match parse_pack(&text) {
            Ok(pack) => out.push(meta_of(&pack, active)),
            Err(e) => crate::runtime_log::warn(&format!("[pack] 跳过损坏套包 {}: {}", fname, e)),
        }
    }
    out.sort_by(|a, b| a.industry.cmp(&b.industry));
    out
}

// ====== 对外 API ======

/// base_common.json 缺失 → warn + Ok(0) (不阻塞启动); 解析失败 → Err
pub fn load_base() -> Result<usize, String> {
    let path = packs_dir().join("base_common.json");
    let text = match read_pack_text(&path) {
        Ok(t) => t,
        Err(_) => {
            crate::runtime_log::warn(&format!("[pack] base_common 缺失: {}", path.display()));
            return Ok(0);
        }
    };
    let pack = parse_pack(&text).map_err(|e| format!("{} ({})", e, path.display()))?;
    let n = pack.entries.len();
    *KB_PACK_BASE.write() = pack.entries;
    // v5.6.1 (老板 9/7 "只有 5 个人设"): 通用接待人设不再占 preset 名额 —
    //   base_common 的 persona (pack_common) upsert 进 persona.json 但不抢 active,
    //   pack_ 前缀在人设选择器天然隐藏; 通用基础方案激活时走 activate_generic_persona。
    if let Some(p) = &pack.persona {
        if let Err(e) = upsert_persona_no_activate(p) {
            crate::runtime_log::warn(&format!("[pack] base persona upsert 失败(不影响 KB): {}", e));
        }
    }
    crate::runtime_log::info(&format!("[pack] base loaded: {} 条", n));
    Ok(n)
}

/// v5.7.1 (老板 9/7 拍板根治): 启动预置全部行业套包内嵌人设进 persona.json。
///   旧逻辑: 包内嵌 persona 只在用户点"应用此方案"时才 sync_persona 进 persona.json →
///   从未 apply 过的方案打开「编辑此人设」显示"当前方案没有可编辑的人设" (老板装机位截图铁证)。
///   镜像人设 is_builtin=true 是只读的 (A17: 命令层拒手动切换/删除; 客户定制走 persona_overrides),
///   每次启动强制 upsert = 出厂定稿跟进的正确通道 (NSIS 升级还原旧 persona.json, 不预置就永远停留老文案)。
///   不改 active / 不动 user_* 自建; 失败只 warn 不阻塞启动。base_common 的 pack_common 由 load_base 自带。
pub fn preload_pack_personas() {
    let dir = packs_dir();
    let rd = match std::fs::read_dir(&dir) {
        Ok(v) => v,
        Err(_) => return,
    };
    let mut files: Vec<std::path::PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .map(|n| {
                    let s = n.to_string_lossy();
                    // 12-01: 云端语料只落密文 .json.dpapi —— 预置人设必须也扫密文, 否则云端包的人设丢
                    is_industry_pack_file_name(&s)
                        || (s.starts_with("industry_") && s.ends_with(".json.dpapi"))
                })
                .unwrap_or(false)
        })
        .collect();
    files.sort();
    let mut synced = 0usize;
    let mut failed = 0usize;
    for path in files {
        let text = match read_pack_text(&path) {
            Ok(t) => t,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        let pack = match parse_pack(&text) {
            Ok(p) => p,
            Err(_) => {
                failed += 1;
                continue;
            }
        };
        // 2026-12-03: 已下线方案不再预置人设 (文件可能还在老客户机上, 只跳过不删)
        if is_deprecated_industry(&pack.industry) {
            failed += 1;
            continue;
        }
        if let Some(pp) = &pack.persona {
            match upsert_persona_no_activate(pp) {
                Ok(()) => synced += 1,
                Err(e) => {
                    failed += 1;
                    crate::runtime_log::warn(&format!("[pack] 预置人设 {} 失败: {}", pp.id, e));
                }
            }
        }
    }
    crate::runtime_log::warn(&format!(
        "[pack] 预置套包人设: {} 成功, {} 跳过/失败",
        synced, failed
    ));
}

/// 激活行业套包 (前端命令入口, 含 persona 联动)
pub fn apply(industry: String) -> Result<usize, String> {
    apply_inner(industry, true)
}

/// persona_sync=false 用于 boot 恢复: KB 装载即可, 不重复写 persona.json
fn apply_inner(industry: String, persona_sync: bool) -> Result<usize, String> {
    if !industry_valid(&industry) {
        return Err(format!(
            "非法 industry 代号: {} (只允许 2-20 位小写字母/数字/下划线)",
            industry
        ));
    }
    if is_deprecated_industry(&industry) {
        return Err(format!("该方案已下线: {} (请改用通用基础方案)", industry));
    }
    let path = packs_dir().join(format!("industry_{}.json", industry));
    if !pack_file_exists(&path) {
        return Err(format!("套包不存在: {}", path.display()));
    }
    // v5.9.92: A→B 切换时先清 A 的业务 KB 向量 (防旧行业问答漏进新行业回答);
    //   同包重复 apply (boot 恢复/误点) 不清, 保留已嵌向量
    if let Some(old) = ACTIVE_PACK_INDUSTRY.read().clone() {
        if old != industry {
            crate::kb::business_clear();
            crate::kb_embedding::purge_business_vectors(&old);
        }
    }
    let pack = read_pack_recover(&industry)?;
    let n = pack.entries.len();
    *KB_PACK_ACTIVE.write() = pack.entries;
    *ACTIVE_PACK_INDUSTRY.write() = Some(industry.clone());
    // v5.9.92: 业务知识库随套包装载 (老板 12-10 拍板 A 套包 = A 人设 + A 业务知识库)。
    //   文件不存在 = 空库不算错; parse 失败由 kb::business_load 自行备份降级。
    let biz_n = crate::kb::business_load(&industry);
    if persona_sync {
        // A19 方案卡模型: 启用方案 = 话术 + 人设一体。人设来源优先级: 用户覆盖 > 包内置
        let ov = read_state().persona_overrides.get(&industry).cloned();
        match ov {
            Some(pid) => {
                if set_persona_active(&pid).is_err() {
                    // 覆盖人设已被删除 → 回退包内置
                    crate::runtime_log::warn(&format!("[pack] 覆盖人设 {} 不存在, 回退包内置", pid));
                    if let Some(p) = &pack.persona {
                        let _ = sync_persona(p);
                    }
                } else {
                    crate::runtime_log::info(&format!("[pack] apply persona(override): {}", pid));
                }
            }
            None => {
                if let Some(p) = &pack.persona {
                    // persona.json 读写失败只 warn, 不让 apply 失败 (KB 装载才是主目标)
                    if let Err(e) = sync_persona(p) {
                        crate::runtime_log::warn(&format!("[pack] persona 同步失败(不影响 KB): {}", e));
                    }
                } else if industry == "edu" {
                    // 2026-09-07 拍板: edu 套包无内嵌 persona → 默认切 builtin course_consultant
                    //   5 个套包对应 5 个人设: b2b/ecommerce/onsite/local_store/hr 各自内嵌;
                    //   edu 由 builtin 接管 (course_consultant: 课程顾问)
                    match set_persona_active("course_consultant") {
                        Ok(()) => crate::runtime_log::info("[pack] apply persona(builtin fallback): course_consultant"),
                        Err(e) => crate::runtime_log::warn(&format!("[pack] edu 切 builtin course_consultant 失败(不影响): {}", e)),
                    }
                }
            }
        }
    }
    save_state();
    crate::runtime_log::info(&format!("[pack] apply {}: 话术 {} 条 + 业务知识库 {} 条", industry, n, biz_n));
    Ok(n)
}

/// 套包 persona upsert 进 persona.json 并设 active + 刷新内存缓存
/// A17(老板 9/3 拍板): 镜像人设强制 is_builtin=true (包 JSON 里写成 false 属内容瑕疵, 代码层兜底),
///   人设页将其渲染为只读"行业套包人设"组, 手动切换/删除在 lib.rs 命令层拒绝
fn sync_persona(p: &PersonaPreset) -> Result<(), String> {
    let mut preset = p.clone();
    preset.is_builtin = true;
    let path = crate::screenshot::data_path("persona.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("read persona.json: {}", e))?;
    let mut store: crate::ai::PersonaStore = serde_json::from_str(&text)
        .map_err(|e| format!("parse persona.json: {}", e))?;
    match store.presets.iter_mut().find(|x| x.id == preset.id) {
        Some(existing) => *existing = preset.clone(),
        None => store.presets.push(preset.clone()),
    }
    store.active = preset.id.clone();
    let json = serde_json::to_string_pretty(&store).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("write persona.json: {}", e))?;
    crate::ai::AI_CLIENT.load_personas();
    crate::runtime_log::info(&format!("[pack] persona upsert+active: {}", preset.id));
    Ok(())
}

/// 切换到通用基础方案 (原"卸载"): 话术退回 base, 人设切到通用方案人设 (A19 方案卡模型)
pub fn unload() -> Result<(), String> {
    // v5.9.92: 清业务 KB 前先记下旧 industry — 其向量行 (packbusiness:{industry}::*)
    //   留在索引里会被 kb_matcher 向量路命中后反查落空成"无主知识"答出, 必须清
    let old = ACTIVE_PACK_INDUSTRY.read().clone();
    KB_PACK_ACTIVE.write().clear();
    crate::kb::business_clear();
    *ACTIVE_PACK_INDUSTRY.write() = None;
    save_state();
    activate_generic_persona();
    if let Some(ind) = old {
        crate::kb_embedding::purge_business_vectors(&ind);
    }
    crate::runtime_log::info("[pack] unload: 已切换到通用基础方案");
    Ok(())
}

/// v5.6.1: persona upsert 但不改 active — base_common 的通用接待人设专用
fn upsert_persona_no_activate(p: &PersonaPreset) -> Result<(), String> {
    let mut preset = p.clone();
    preset.is_builtin = true;
    let path = crate::screenshot::data_path("persona.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("read persona.json: {}", e))?;
    let mut store: crate::ai::PersonaStore = serde_json::from_str(&text)
        .map_err(|e| format!("parse persona.json: {}", e))?;
    match store.presets.iter_mut().find(|x| x.id == preset.id) {
        Some(existing) => *existing = preset.clone(),
        None => store.presets.push(preset),
    }
    let json = serde_json::to_string_pretty(&store).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("write persona.json: {}", e))?;
    crate::ai::AI_CLIENT.load_personas();
    Ok(())
}

/// A19: 通用方案人设 = generic_persona ?? pack_common (base_common 内置的通用接待); 校验失败回退 pack_common
fn activate_generic_persona() {
    let pid = read_state()
        .generic_persona
        .unwrap_or_else(|| "pack_common".to_string());
    if set_persona_active(&pid).is_err() {
        let _ = set_persona_active("pack_common");
    }
}

/// 校验 preset_id 存在于 persona.json, 存在则设为 active (AI_CLIENT 持久化)
fn set_persona_active(pid: &str) -> Result<(), String> {
    let path = crate::screenshot::data_path("persona.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("read persona.json: {}", e))?;
    let store: crate::ai::PersonaStore = serde_json::from_str(&text)
        .map_err(|e| format!("parse persona.json: {}", e))?;
    if !store.presets.iter().any(|p| p.id == pid) {
        return Err(format!("人设不存在: {}", pid));
    }
    crate::ai::AI_CLIENT.set_active(pid);
    Ok(())
}

/// A19: 设置某行业包的人设覆盖。包在激活态则立即生效, 否则只记覆盖 (下次启用生效)
pub fn set_persona(industry: String, preset_id: String) -> Result<(), String> {
    if !industry_valid(&industry) {
        return Err(format!("非法 industry 代号: {}", industry));
    }
    // 先校验 preset 存在 (不动当前 active)
    {
        let path = crate::screenshot::data_path("persona.json");
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("read persona.json: {}", e))?;
        let store: crate::ai::PersonaStore = serde_json::from_str(&text)
            .map_err(|e| format!("parse persona.json: {}", e))?;
        if !store.presets.iter().any(|p| p.id == preset_id) {
            return Err(format!("人设不存在: {}", preset_id));
        }
    }
    let is_active = active_industry().as_deref() == Some(industry.as_str());
    if is_active {
        crate::ai::AI_CLIENT.set_active(&preset_id);
    }
    let mut st = read_state();
    st.persona_overrides.insert(industry.clone(), preset_id.clone());
    write_state_obj(&st)?;
    crate::runtime_log::info(&format!(
        "[pack] set persona override: {} → {} (立即生效={})", industry, preset_id, is_active
    ));
    Ok(())
}

/// A19: 清除某行业包的人设覆盖, 回退包内置。包在激活态则立即切回内置人设
pub fn reset_persona(industry: String) -> Result<(), String> {
    if !industry_valid(&industry) {
        return Err(format!("非法 industry 代号: {}", industry));
    }
    let mut st = read_state();
    st.persona_overrides.remove(&industry);
    write_state_obj(&st)?;
    if active_industry().as_deref() == Some(industry.as_str()) {
        let path = packs_dir().join(format!("industry_{}.json", industry));
        if let Ok(text) = read_pack_text(&path) {
            if let Ok(pack) = parse_pack(&text) {
                if let Some(p) = &pack.persona {
                    let _ = sync_persona(p);
                }
            }
        }
    }
    crate::runtime_log::info(&format!("[pack] reset persona override: {}", industry));
    Ok(())
}

/// A19: 设置通用基础方案的人设。当前无激活包则立即生效, 否则只记 (下次切到通用时生效)
pub fn set_generic_persona(preset_id: String) -> Result<(), String> {
    // 校验 preset 存在 (不动当前 active)
    {
        let path = crate::screenshot::data_path("persona.json");
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("read persona.json: {}", e))?;
        let store: crate::ai::PersonaStore = serde_json::from_str(&text)
            .map_err(|e| format!("parse persona.json: {}", e))?;
        if !store.presets.iter().any(|p| p.id == preset_id) {
            return Err(format!("人设不存在: {}", preset_id));
        }
    }
    if active_industry().is_none() {
        crate::ai::AI_CLIENT.set_active(&preset_id);
    }
    let mut st = read_state();
    st.generic_persona = Some(preset_id.clone());
    write_state_obj(&st)?;
    crate::runtime_log::info(&format!("[pack] set generic persona: {}", preset_id));
    Ok(())
}

/// A19: 给前端的方案状态 (overrides 表 + 通用方案人设 id)
#[derive(Clone, Debug, Serialize)]
pub struct PackStateInfo {
    pub overrides: std::collections::HashMap<String, String>,
    pub generic_persona: Option<String>,
    pub active: Option<String>,
}

pub fn state_info() -> PackStateInfo {
    let st = read_state();
    PackStateInfo { overrides: st.persona_overrides, generic_persona: st.generic_persona, active: st.active }
}

/// 写激活状态 (失败只 warn) — 保留 persona_overrides/generic_persona, 只更新 active
pub fn save_state() {
    let mut st = read_state();
    st.active = ACTIVE_PACK_INDUSTRY.read().clone();
    if let Err(e) = write_state_obj(&st) {
        crate::runtime_log::warn(&format!("[pack] save_state: {}", e));
    }
}

fn write_state_obj(st: &PackState) -> Result<(), String> {
    let path = state_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let s = serde_json::to_string_pretty(st).map_err(|e| format!("serialize pack_state: {}", e))?;
    std::fs::write(&path, s).map_err(|e| format!("write {}: {}", path.display(), e))
}

fn read_state() -> PackState {
    std::fs::read_to_string(state_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// 启动入口 (lib.rs setup 后台线程调用): base → 恢复激活包; 一切失败只 warn 不阻塞
pub fn boot() {
    let base_n = match load_base() {
        Ok(n) => n,
        Err(e) => {
            crate::runtime_log::warn(&format!("[pack] base 加载失败: {}", e));
            0
        }
    };
    // v5.7.1 (老板 9/7 拍板根治): 预置全部行业包内嵌人设, 未 apply 的方案「编辑此人设」不再为空
    preload_pack_personas();
    let mut active_name = "none".to_string();
    let mut st = read_state();
    // 2026-12-03: 已下线方案(weikeai)曾被激活过 → 清掉 active 回落通用基础方案 (只改状态, 不删包文件)
    if let Some(a) = st.active.clone().filter(|a| industry_valid(a)) {
        if is_deprecated_industry(&a) {
            crate::runtime_log::warn(&format!(
                "[pack] boot: 激活方案 {} 已下线, 回落通用基础方案",
                a
            ));
            st.active = None;
            let _ = write_state_obj(&st);
        }
    }
    if let Some(ind) = st.active.clone().filter(|a| industry_valid(a)) {
        match apply_inner(ind.clone(), false) {
            Ok(n) => {
                crate::runtime_log::info(&format!("[pack] boot apply {}: {} 条", ind, n));
                active_name = ind;
            }
            Err(e) => crate::runtime_log::warn(&format!("[pack] boot apply FAIL: {}", e)),
        }
    }
    // warn 级别: release 也可见 (runtime_log INFO 在 release 是 no-op)
    crate::runtime_log::warn(&format!("[pack] boot: base={} 条, active={}", base_n, active_name));
}

/// 当前激活行业包条目快照 (kb.rs 挂载用)
pub fn pack_entries_industry() -> Vec<KbEntry> {
    KB_PACK_ACTIVE.read().clone()
}

/// base 常驻条目快照 (kb.rs 挂载用)
pub fn pack_entries_base() -> Vec<KbEntry> {
    KB_PACK_BASE.read().clone()
}

/// 当前激活 industry 代号 (无则 None)
pub fn active_industry() -> Option<String> {
    ACTIVE_PACK_INDUSTRY.read().clone()
}

/// 可激活套包列表 (扫 packs_dir, 目录不存在返回空)
pub fn list_available() -> Vec<PackMeta> {
    metas_from_dir(&packs_dir(), active_industry().as_deref())
}

// ====== v5.9.19 大脑上云 (老板 9/20 拍板 "1,2,3都上云"): 云端语料注入通道 ======
// 安装包不再携带出厂语料 (tools/build_installer.ps1 新闸) — data/packs/ 自此由云端语料
// 下发自更新 (cloud_brain::apply_corpus → 这里), 方案卡/条目编辑/人设预载全部复用既有机制。

/// 云端语料包落盘 (key = "base_common" | "industry_<代号>")。内容没变返回 Ok(false) 不写。
pub fn ingest_cloud_pack_file(key: &str, pack: &IndustryPackFile) -> Result<bool, String> {
    let legal = key == "base_common"
        || (key.starts_with("industry_")
            && industry_valid(&key["industry_".len()..])
            && !is_deprecated_industry(&key["industry_".len()..]));
    if !legal {
        return Err(format!("非法语料包 key: {}", key));
    }
    let dir = packs_dir();
    if !dir.is_dir() {
        std::fs::create_dir_all(&dir).map_err(|e| format!("create packs dir: {e}"))?;
    }
    let path = dir.join(format!("{}.json", key));
    // 内容比对走 serde_json::Value (IndustryPackFile 未 derive PartialEq); 密文优先读
    let same = read_pack_text(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|cur| serde_json::to_value(pack).ok().map(|new| cur == new));
    if same == Some(true) {
        return Ok(false);
    }
    let text = serde_json::to_string_pretty(pack).map_err(|e| format!("serialize pack: {e}"))?;
    // 12-01: 云端商业语料不落明文 —— 写 DPAPI 密文 (.json.dpapi), 明文不再产生
    write_pack_text(&path, &text)?;
    Ok(true)
}

/// 人设预设注入 (内容没变不写盘) — 云端出厂定稿跟进通道, 替代旧 include_str 编译期内嵌
pub fn upsert_persona_if_changed(p: &PersonaPreset) -> Result<(), String> {
    let path = crate::screenshot::data_path("persona.json");
    let same = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<crate::ai::PersonaStore>(&t).ok())
        .map(|store| match store.presets.iter().find(|x| x.id == p.id) {
            Some(cur) => {
                serde_json::to_value(cur).ok() == serde_json::to_value(p).ok()
            }
            None => false,
        });
    if same == Some(true) {
        return Ok(());
    }
    upsert_persona_no_activate(p)
}

/// 云端语料落盘后重载 statics (base 常驻 + 当前激活行业包), 不动 persona/active 状态
pub fn reload_from_dir() {
    if let Err(e) = load_base() {
        crate::runtime_log::warn(&format!("[pack] 云端语料重载 base 失败: {}", e));
    }
    if let Some(ind) = read_state().active.filter(|a| industry_valid(a)) {
        if let Err(e) = apply_inner(ind.clone(), false) {
            crate::runtime_log::warn(&format!("[pack] 云端语料重载激活包 {} 失败: {}", ind, e));
        }
    }
}

// ====== A16(老板 9/3 拍板): 套包条目编辑 (商家可改回复/关键词, 增删条目) ======

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 规整 keywords: 去首尾空白 / 去空串 / 去重 (保持原顺序)
fn clean_keywords(raw: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for k in raw {
        let t = k.trim().to_string();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// 读包文件, 含损坏自愈: 解析失败自动用 .kwbak 回滚后重试 (写坏包=静默丢包的防线)
fn read_pack_recover(industry: &str) -> Result<IndustryPackFile, String> {
    let path = packs_dir().join(format!("industry_{}.json", industry));
    let text = read_pack_text(&path)?;
    match parse_pack(&text) {
        Ok(p) => Ok(p),
        Err(e) => {
            let bak = packs_dir().join(format!("industry_{}.json.kwbak", industry));
            if !pack_file_exists(&bak) {
                return Err(format!("{} (无 .kwbak 备份可回滚)", e));
            }
            let bak_text = read_pack_text(&bak)
                .map_err(|e| format!("读备份失败 {}: {}", bak.display(), e))?;
            let pack = parse_pack(&bak_text)
                .map_err(|e| format!("{} ; 备份 {} 也损坏", e, bak.display()))?;
            // 回滚也用加密写 (备份内容同样是商业语料, 不落明文)
            write_pack_text(&path, &bak_text)
                .map_err(|e| format!("回滚写入失败: {}", e))?;
            crate::runtime_log::warn(&format!("[pack] {} 损坏, 已自动回滚 .kwbak: {}", path.display(), e));
            Ok(pack)
        }
    }
}

/// 原子写回: 现文件先备份 .kwbak → 写临时文件 → 回读校验, 校验失败自动回滚
/// 任何一步失败都保证磁盘上的原包可读 (12-01: 主文件与备份全部走 DPAPI 密文)
fn write_pack(industry: &str, pack: &IndustryPackFile) -> Result<(), String> {
    let path = packs_dir().join(format!("industry_{}.json", industry));
    let bak = packs_dir().join(format!("industry_{}.json.kwbak", industry));
    let prev = read_pack_text(&path).ok();
    let json = serde_json::to_string_pretty(pack).map_err(|e| format!("serialize: {}", e))?;
    write_pack_text(&path, &json).map_err(|e| format!("写临时文件失败 (原文件未动): {}", e))?;
    // 写后校验: 解密 + 解析都要通
    if let Err(e) = read_pack_text(&path).and_then(|t| parse_pack(&t)) {
        if let Some(prev) = prev {
            let _ = write_pack_text(&path, &prev);
        }
        return Err(format!("写后校验失败, 已回滚: {}", e));
    }
    // 校验通过后再留备份 (备份 = 覆盖前内容)
    if let Some(prev) = prev {
        if let Err(e) = write_pack_text(&bak, &prev) {
            crate::runtime_log::warn(&format!("[pack] .kwbak 备份写入失败 (主文件已写好): {}", e));
        }
    }
    Ok(())
}

/// 编辑的包若正处激活态, 同步刷新内存容器 (立即生效, 无需重新启用)
fn refresh_active_memory(industry: &str, pack: &IndustryPackFile) {
    if active_industry().as_deref() == Some(industry) {
        *KB_PACK_ACTIVE.write() = pack.entries.clone();
    }
}

/// 列出指定行业包全部条目 (直接读文件, 非激活包也可查看)
pub fn entry_list(industry: String) -> Result<Vec<KbEntry>, String> {
    if !industry_valid(&industry) {
        return Err(format!("非法 industry 代号: {}", industry));
    }
    let pack = read_pack_recover(&industry)?;
    Ok(pack.entries)
}

/// 编辑条目 (按 q 定位): 改答案 + keywords
pub fn entry_edit(industry: String, q: String, new_a: String, new_keywords: Vec<String>) -> Result<usize, String> {
    let a = new_a.trim().to_string();
    if a.is_empty() {
        return Err("答案不能为空".into());
    }
    let keywords = clean_keywords(new_keywords);
    if keywords.is_empty() {
        return Err("keywords 不能为空 (至少 1 个触发词)".into());
    }
    let mut pack = read_pack_recover(&industry)?;
    let mut found = false;
    for e in pack.entries.iter_mut() {
        if e.q == q {
            e.a = a;
            e.keywords = keywords;
            found = true;
            break;
        }
    }
    if !found {
        return Err(format!("条目不存在: {}", q));
    }
    pack.updated_at = now_secs();
    write_pack(&industry, &pack)?;
    refresh_active_memory(&industry, &pack);
    crate::runtime_log::info(&format!("[pack] entry edit {}: {}", industry, q));
    Ok(1)
}

/// 新增条目 (q 不可重复; source=manual, source_ref=pack:{industry}, priority=5)
pub fn entry_add(industry: String, q: String, a: String, keywords: Vec<String>, category: Option<String>) -> Result<usize, String> {
    let q = q.trim().to_string();
    if q.is_empty() {
        return Err("问题不能为空".into());
    }
    let a = a.trim().to_string();
    if a.is_empty() {
        return Err("答案不能为空".into());
    }
    let keywords = clean_keywords(keywords);
    if keywords.is_empty() {
        return Err("keywords 不能为空 (至少 1 个触发词)".into());
    }
    let mut pack = read_pack_recover(&industry)?;
    if pack.entries.iter().any(|e| e.q == q) {
        return Err(format!("已有同问题条目: {}", q));
    }
    let cat = category
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "自定义".to_string());
    pack.entries.push(KbEntry {
        q,
        a,
        keywords,
        category: cat,
        priority: 5,
        source: "manual".to_string(),
        created_at: now_secs(),
        checked_at: 0,
        source_ref: format!("pack:{}", industry),
        scope: crate::kb::default_scope(),
    });
    let n = pack.entries.len();
    pack.updated_at = now_secs();
    write_pack(&industry, &pack)?;
    refresh_active_memory(&industry, &pack);
    crate::runtime_log::info(&format!("[pack] entry add {} → 共 {} 条", industry, n));
    Ok(1)
}

/// 删除条目 (按 q)
pub fn entry_delete(industry: String, q: String) -> Result<usize, String> {
    let mut pack = read_pack_recover(&industry)?;
    let before = pack.entries.len();
    pack.entries.retain(|e| e.q != q);
    let removed = before - pack.entries.len();
    if removed == 0 {
        return Err(format!("条目不存在: {}", q));
    }
    pack.updated_at = now_secs();
    write_pack(&industry, &pack)?;
    refresh_active_memory(&industry, &pack);
    crate::runtime_log::info(&format!("[pack] entry delete {}: 剩 {} 条", industry, pack.entries.len()));
    Ok(removed)
}

// ====== 单测 (纯逻辑, 无 exe 相对 IO) ======

#[cfg(test)]
mod tests {
    use super::*;

    // v5.7.1 (老板 9/7 拍板根治): 预置逻辑文件名过滤 — .bak/.kwbak 残留绝不进预置 (防脏数据上脸)
    #[test]
    fn is_industry_pack_file_name_only_plain_json() {
        assert!(is_industry_pack_file_name("industry_ecommerce.json"));
        assert!(is_industry_pack_file_name("industry_hr.json"));
        assert!(!is_industry_pack_file_name("industry_b2b.json.bak_a26"));
        assert!(!is_industry_pack_file_name("industry_local_store.json.kwbak"));
        assert!(!is_industry_pack_file_name("base_common.json")); // base 由 load_base 单独管
        assert!(!is_industry_pack_file_name("industry_notes.txt"));
    }

    // v5.7.1: 出厂定稿一致性闸 — 5 个行业包必须带内嵌人设 (id/名称/200~330 字/3 examples),
    //   任何一次"精简定稿"改了 repo 包文件忘了配套 → 启动预置会把空/短人设上客户机脸, 该测试在 CI 挡下
    // 2026-12-03: 微客AI·销售方案(industry_weikeai)下线, 从出厂闸移除
    #[test]
    fn factory_packs_have_finalized_embedded_persona() {
        let cases = [
            ("industry_b2b.json", "pack_b2b", "批发档口老板"),
            ("industry_ecommerce.json", "pack_ecommerce", "电商店主"),
            ("industry_onsite.json", "pack_onsite", "上门调度师傅"),
            ("industry_local_store.json", "pack_local_store", "门店店长"),
            ("industry_hr.json", "pack_hr", "HR经理"),
        ];
        for (file, want_id, want_name) in cases {
            let text = match file {
                "industry_b2b.json" => include_str!("../../data/packs/industry_b2b.json"),
                "industry_ecommerce.json" => include_str!("../../data/packs/industry_ecommerce.json"),
                "industry_onsite.json" => include_str!("../../data/packs/industry_onsite.json"),
                "industry_local_store.json" => include_str!("../../data/packs/industry_local_store.json"),
                _ => include_str!("../../data/packs/industry_hr.json"),
            };
            let pack = parse_pack(text).unwrap_or_else(|e| panic!("{} 解析失败: {}", file, e));
            let p = pack.persona.unwrap_or_else(|| panic!("{} 缺内嵌 persona", file));
            assert_eq!(p.id, want_id, "{} 内嵌 id 漂移", file);
            assert_eq!(p.name, want_name, "{} 内嵌 name 漂移", file);
            let chars = p.system_prompt.chars().filter(|c| !c.is_whitespace()).count();
            assert!((200..=330).contains(&chars), "{} prompt 去空格 {} 字越界", file, chars);
            assert!(p.examples.len() >= 2, "{} examples 少于 2 条", file);
        }
        // edu 例外: 无内嵌 persona, 走 kb_pack 代码层联动 builtin course_consultant (9/7 拍板)
        let edu = parse_pack(include_str!("../../data/packs/industry_edu.json")).expect("edu 解析");
        assert!(edu.persona.is_none(), "edu 不应带内嵌 persona (builtin 接管)");
    }

    // v5.8.10: 通用基础方案的人设纳入出厂定稿闸。v5.9.27 起它=通用接待 (微客AI销售QA已拆往
    //   industry_weikeai), 仍是 pack_state.generic_persona 的默认落点, load_base() 启动 upsert。
    //   产品知识条目锁 (报价/试用/退款/激活/安全 + 封版价) 随拆包平移到 industry_weikeai 守卫。
    #[test]
    fn base_common_is_sales_consultant_with_finalized_product_kb() {
        // v5.9.27 (老板 9/22 令"首下体验"): base_common 只留通用商家场景, 微客AI自身销售QA
        //   拆到 industry_weikeai — 否则商家客户的"多少钱"会被灌微客AI价格表 (首下污染)。
        let base = parse_pack(include_str!("../../data/packs/base_common.json"))
            .expect("base_common.json 解析失败");
        let bp = base.persona.expect("base_common 必须带内嵌 persona (通用基础方案的人设)");
        assert_eq!(bp.id, "pack_common", "人设 id 漂移: activate_generic_persona 按此 id 回落");
        assert_eq!(bp.name, "通用接待");
        assert!(bp.system_prompt.contains("别承认也别解释"), "人设必须对齐 9/22 岔开裁决");
        let chars = bp.system_prompt.chars().filter(|c| !c.is_whitespace()).count();
        assert!((100..=260).contains(&chars), "prompt 去空格 {} 字越界 (出厂区间 100~260)", chars);

        // 拆包守卫: 微客AI自身产品 QA 不得留在 base_common (商家机器人会被污染)
        let qs: Vec<&str> = base.entries.iter().map(|e| e.q.as_str()).collect();
        for must_not in ["多少钱 / 价格表", "有免费试用吗", "能退款吗", "付款后多久生效 / 怎么激活"] {
            assert!(!qs.contains(&must_not), "微客AI产品条目 \"{}\" 残留在 base_common (拆包回退)", must_not);
        }
        // 2026-12-03 老板令「微客AI·销售方案不要了」: 该套包已下线, repo 内不得再出现包文件;
        //   老客户机上的残留文件由 is_deprecated_industry 三层拒绝 (列表/激活/云端落盘)。
        assert!(is_deprecated_industry("weikeai"));
        assert!(!is_deprecated_industry("ecommerce"));
    }

    // 2026-12-03: 销售人设(microai_sales)随套包一起下线 —— 出厂 persona.json 不得再带它;
    //   保留的出厂人设必须内容完整 (有 prompt、有示例), 防"空壳人设上客户机脸"。
    #[test]
    fn factory_persona_json_has_no_deprecated_sales_preset() {
        let store: crate::ai::PersonaStore =
            serde_json::from_str(include_str!("../../data/persona.json")).expect("persona.json 解析失败");
        for gone in ["microai_sales", "pack_weikeai"] {
            assert!(
                !store.presets.iter().any(|p| p.id == gone),
                "已下线人设 {} 仍在出厂 persona.json",
                gone
            );
        }
        for p in store.presets.iter().filter(|p| p.is_builtin) {
            let chars = p.system_prompt.chars().filter(|c| !c.is_whitespace()).count();
            assert!(chars >= 100, "出厂人设 {} system_prompt 只有 {} 字 (空壳)", p.id, chars);
            assert!(!p.examples.is_empty(), "出厂人设 {} 缺对话示例 (examples 进提示词, 空=没示范)", p.id);
        }
    }

    const GOOD: &str = r#"{
        "pack_version": 1, "industry": "testind", "name": "测试包", "icon": "x",
        "description": "d", "author": "a", "updated_at": 1788359174, "persona": null,
        "entries": [
            {"q": "在吗", "a": "在的", "keywords": ["在吗", "你好"], "category": "寒暄",
             "priority": 5, "source": "manual", "created_at": 1788359174,
             "source_ref": "pack:common", "locked": false}
        ]
    }"#;

    #[test]
    fn parse_pack_ok_with_numeric_fields_and_unknown_locked() {
        let pack = parse_pack(GOOD).expect("合法 JSON 应解析成功");
        assert_eq!(pack.pack_version, 1);
        assert_eq!(pack.updated_at, 1788359174);
        assert_eq!(pack.entries.len(), 1);
        assert_eq!(pack.entries[0].priority, 5);
        assert_eq!(pack.entries[0].created_at, 1788359174);
        // locked 字段 KbEntry 没有 → serde 忽略未知字段不报错
        assert_eq!(pack.entries[0].keywords, vec!["在吗".to_string(), "你好".to_string()]);
    }

    #[test]
    fn clean_keywords_trims_dedups_and_drops_empty() {
        let out = clean_keywords(vec![
            " 发货 ".into(), "发货".into(), "".into(), "  ".into(), "现货".into(), "发货 ".into(),
        ]);
        assert_eq!(out, vec!["发货".to_string(), "现货".to_string()]);
        assert!(clean_keywords(vec!["  ".into(), "".into()]).is_empty());
    }

    #[test]
    fn industry_valid_rejects_traversal_and_bad_chars() {
        assert!(!industry_valid("../x"));
        assert!(!industry_valid("a/b"));
        assert!(!industry_valid("ECOMMERCE")); // 大写拒绝
        assert!(!industry_valid("a")); // 长度 <2 拒绝
        assert!(!industry_valid(""));
        assert!(!industry_valid("b.2")); // 点号拒绝 (路径穿越)
        assert!(industry_valid("ecommerce"));
        assert!(industry_valid("local_store"));
        assert!(industry_valid("onsite"));
        // 9/22 修复: 数字放开 — 出厂包 b2b 的代号带数字, 旧规则判它非法致整包被屏蔽
        assert!(industry_valid("b2b"));
        assert!(industry_valid("e1"));
        assert!(industry_valid("a1_b2"));
    }

    #[test]
    fn persona_null_and_missing_both_tolerated() {
        // persona: null
        let p1 = parse_pack(GOOD).expect("persona null 应容错");
        assert!(p1.persona.is_none());
        // persona 字段整体缺失
        let no_persona = r#"{"pack_version":1,"industry":"ab","name":"x"}"#;
        let p2 = parse_pack(no_persona).expect("persona 缺失应容错");
        assert!(p2.persona.is_none());
        assert!(p2.entries.is_empty());
    }

    #[test]
    fn persona_present_parsed_into_preset() {
        let with_persona = r#"{
            "pack_version": 1, "industry": "testind", "name": "测试包",
            "persona": {"id": "pack_testind", "name": "测试客服", "scene": "s",
                        "icon": "i", "description": "d",
                        "system_prompt": "你是测试客服", "is_builtin": true},
            "entries": []
        }"#;
        let pack = parse_pack(with_persona).expect("persona 非 null 应解析");
        let p = pack.persona.expect("persona 应存在");
        assert_eq!(p.id, "pack_testind");
        assert_eq!(p.system_prompt, "你是测试客服");
        assert!(p.is_builtin);
    }

    #[test]
    fn pack_version_must_be_number_not_string() {
        // 契约: pack_version 是数字; 旧 spec 文档写 String 是错的 → 字符串应解析失败
        let bad = r#"{"pack_version":"1","industry":"ab","name":"x"}"#;
        assert!(parse_pack(bad).is_err());
    }

    #[test]
    fn metas_from_dir_skips_corrupt_and_kwbak() {
        let dir = std::env::temp_dir().join(format!(
            "kbpack_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);
        // 合法包
        std::fs::write(dir.join("industry_testind.json"), GOOD).unwrap();
        // 损坏 JSON → 应跳过不炸整表
        std::fs::write(dir.join("industry_broken.json"), "{ not json").unwrap();
        // 备份文件 → 应被扩展名过滤
        std::fs::write(dir.join("industry_testind.json.kwbak"), GOOD).unwrap();
        // base_common → 应被前缀过滤
        std::fs::write(dir.join("base_common.json"), GOOD).unwrap();
        // 2026-12-03: 已下线套包 → 列表不出现 (文件留着, 但绝不再上卡片)
        std::fs::write(
            dir.join("industry_weikeai.json"),
            GOOD.replace("\"testind\"", "\"weikeai\""),
        )
        .unwrap();

        let metas = metas_from_dir(&dir, Some("testind"));
        assert_eq!(metas.len(), 1, "只应剩 1 个合法套包: {:?}", metas);
        assert_eq!(metas[0].industry, "testind");
        assert_eq!(metas[0].entry_count, 1);
        assert!(metas[0].active, "active 应按传入代号比对");
        assert!(!metas[0].has_persona);

        let metas_none = metas_from_dir(&dir, None);
        assert_eq!(metas_none.len(), 1);
        assert!(!metas_none[0].active);

        // 目录不存在 → 空 Vec
        assert!(metas_from_dir(&dir.join("no_such_dir"), None).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ===== 12-01 安全审计: 商业语料落盘加密 (DPAPI 侧车) =====

    fn tmp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kbpack_{}_{}_{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// 写盘必须是密文且删掉同名明文; 读回来逐字节一致。
    #[test]
    fn write_pack_text_encrypts_and_removes_plaintext() {
        let dir = tmp_dir("enc");
        let path = dir.join("industry_testind.json");
        std::fs::write(&path, GOOD).unwrap(); // 老版明文存量
        write_pack_text(&path, GOOD).expect("加密写盘应成功");
        assert!(enc_path(&path).is_file(), "密文侧车必须存在");
        assert!(!path.is_file(), "写密文后明文必须被删掉");
        let raw = std::fs::read_to_string(enc_path(&path)).unwrap();
        assert!(!raw.contains("在吗"), "落盘内容不得出现语料明文");
        assert!(raw.starts_with("dpapi:"), "必须是 DPAPI 密文格式");
        assert_eq!(read_pack_text(&path).expect("读回应成功"), GOOD);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 明文与密文并存时按 pack_version 取新的 (升级安装会重新铺出厂明文包)。
    #[test]
    fn reader_prefers_higher_pack_version_between_cipher_and_plain() {
        let dir = tmp_dir("ver");
        let path = dir.join("industry_testind.json");
        let v2 = GOOD.replace("\"pack_version\": 1", "\"pack_version\": 2");
        write_pack_text(&path, &v2).expect("写密文应成功");
        // 模拟升级: NSIS 又铺了一份旧明文
        std::fs::write(&path, GOOD).unwrap();
        let got = read_pack_text(&path).unwrap();
        assert_eq!(pack_version_of(&got), 2, "云端密文更新时必须用密文");
        // 反过来: 明文更新 → 用明文
        let v3 = GOOD.replace("\"pack_version\": 1", "\"pack_version\": 3");
        std::fs::write(&path, &v3).unwrap();
        let got2 = read_pack_text(&path).unwrap();
        assert_eq!(pack_version_of(&got2), 3, "出厂明文更新时必须用明文");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 密文损坏/换机解不开 → 回退明文, 不让整个套包消失。
    #[test]
    fn corrupt_cipher_falls_back_to_plaintext() {
        let dir = tmp_dir("corrupt");
        let path = dir.join("industry_testind.json");
        std::fs::write(enc_path(&path), "dpapi:bm90LXJlYWw=").unwrap();
        std::fs::write(&path, GOOD).unwrap();
        assert_eq!(read_pack_text(&path).unwrap(), GOOD);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
