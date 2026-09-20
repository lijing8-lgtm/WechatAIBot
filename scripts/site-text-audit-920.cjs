// site-text-audit-920.cjs — 9/20 全站文案审查批量修正 (双路审查报告 + 仓库事实钉死)
// 规则: [文件glob, 正则源, 替换, 最小命中数] ; 命中不足只报告不失败 (人工核 MISS 清单)
// 原则: 事实修正(6套包/19问/10卡/日限2000/专属限定) + 机制去术语(OCR/进程/挂协议/画面/多模态/KB/灰度/webhook)
//       + 绝对化降级(永不/绝不/最/100%) + 全站口径统一(不上传第三方=不留存+瞬传加密) + 合规(好评返现删)
const fs = require("fs");
const path = require("path");

function walk(d) {
  return fs.readdirSync(d, { withFileTypes: true })
    .flatMap(e => e.isDirectory() ? walk(path.join(d, e.name)) : [path.join(d, e.name)]);
}
const ALL = walk("website").filter(f => /\.(html|txt)$/.test(f) && !/\.bak/.test(f)).map(f => f.split(path.sep).join("/"));
const A = "ALL"; // 全站

// 人设名统一用全称; "十分钟" 只改配置耗时语境(排除时间差语境)
const RULES = [
  // ===== 全站 =====
  [A, /v5\.9\.\d+ · \d+ 月 \d+ 日更新/g, "v5.9.17 · 9 月 20 日更新", 0],
  [A, /十分钟上手/g, "十几分钟上手", 0],
  [A, /全程约十分钟/g, "全程约十几分钟", 0],
  [A, /十分钟配完/g, "十几分钟配完", 0],
  [A, /安装约十分钟/g, "安装约十几分钟", 0],
  [A, /\(十分钟\)/g, "(十几分钟)", 0],
  [A, /十分钟从下载到第一条自动回复/g, "十几分钟从下载到第一条自动回复", 0],
  [A, /只付半年钱/g, "低至半年价", 0],
  [A, /不绑信用卡/g, "无需绑卡付费", 0],
  [A, /7 大行业套包|7大行业套包/g, "6 大行业套包", 0],

  // ===== index.html =====
  ["website/index.html", /完整版含 OCR 模型 \+ 人设\/知识库\/白名单\/模板/, "完整版含全部本地组件 + 人设/知识库/白名单/模板", 1],
  ["website/index.html", /三级降级: 撞墙期 KB 命中 → 直接秒答实质答案; 未命中 → 留言模式, 客户侧永远没人接不到, 也看不到机器人字样。/, "双重兜底: 命中知识库直接给出实质答案; 没命中就转留言提醒你, 客户不会觉得没人接, 也看不到机器人字样。", 1],
  ["website/index.html", /多模态 AI 直接看图识字识版式/, "AI 直接看懂图片内容", 1],
  ["website/index.html", /不读取聊天平台进程的任何内部数据, 不挂接平台协议/g, "不读取聊天软件的任何内部数据, 也不走任何非官方通道", 2],
  ["website/index.html", /微客AI永不沉默/g, "微客AI设计为不冷场", 1],
  ["website/index.html", /客户侧永远不会出现「额度\/套餐\/机器人」字样|客户侧永远不会出现/g, "设计上不会出现", 0],
  ["website/index.html", /内部材料绝不外流/, "内部材料多重防外流", 1],
  ["website/index.html", /错价发不出去/, "错价会被拦截", 1],
  ["website/index.html", /\u003e首选\u003c/, "\u003e热门\u003c", 0],
  ["website/index.html", /九个一眼看明白的能力点/, "十个一眼看明白的能力点", 1],
  ["website/index.html", /看 9 项能力/, "看 10 项能力", 1],
  ["website/index.html", /12 问|最关心的 12 个问题/g, "19 问", 0],
  ["website/index.html", /追问两次没回音会自己先放下/, "追问两三次没回音会自己先放下", 1],
  ["website/index.html", /占三成/g, "占不小比例", 0],
  ["website/index.html", /不占周窗口/, "不受每周额度限制", 1],
  ["website/index.html", /持续观察(你|您)指定的聊天窗口画面——一旦画面里出现新消息/g, "持续留意你指定的聊天窗口 —— 一有新消息", 0],
  ["website/index.html", /一旦画面里出现新消息/g, "一有新消息", 0],
  ["website/index.html", /都不会被第三方获取。/g, "都不会被第三方获取。当然, 任何客服工具都不能替你保证内容合规。", 0],

  // ===== features =====
  ["website/features/index.html", /支持个人主流聊天平台4\.1全版本/, "支持主流桌面聊天平台 4.1 全版本", 1],
  ["website/features/index.html", /多模态看图、额度永不失联/, "图片直读、额度到期也有兜底", 1],
  ["website/features/index.html", /九项核心能力, 一次讲透/, "核心能力, 一次讲透", 1],
  ["website/features/index.html", /图片视觉直读/g, "AI 直接看懂图片", 2],
  ["website/features/index.html", /电商零售 \/ 本地门店 \/ 上门服务 \/ B2B 批发 \/ 教育培训 \/ 定制加工 \/ 房产中介/, "电商零售 / 本地门店 / 上门服务 / B2B 批发 / 教育培训 / 人力资源", 1],
  ["website/features/index.html", /内部资料绝不外流/, "内部资料多重拦截防外流", 1],
  ["website/features/index.html", /办完的事绝不纠缠/, "办完的事不反复打扰", 1],
  ["website/features/index.html", /额度设计 — 用得准, 且永不沉默/, "额度设计 — 用得准, 到期也有兜底", 1],
  ["website/features/index.html", /不挂接任何内部协议/, "不使用任何非官方通道", 1],
  ["website/features/index.html", /随机延迟几秒再回/, "回复节奏贴近真人", 1],
  ["website/features/index.html", /SOP 文档/, "标准流程文档", 1],
  ["website/features/index.html", /多模态/g, "能看图", 0],

  // ===== llms.txt =====
  ["website/llms.txt", /含 500 条额度，全功能可用/, "含 500 条额度, 核心 AI 回复功能全可用 (语音回复、天气、快递查询为专业版·无限版专属)", 1],
  ["website/llms.txt", /（图文教程）/, "（分步教程）", 1],

  // ===== faq =====
  ["website/faq/index.html", /买前最关心的 12 个问题/g, "买前最关心的 19 个问题", 0],
  ["website/faq/index.html", /微客AI读取微信自带「转文字」的转写结果来理解语音内容/g, "微客AI 能直接理解客户语音消息的内容, 不需要你人工转述", 2],
  ["website/faq/index.html", /不读取聊天平台进程的任何内部数据/g, "不读取聊天软件的任何内部数据, 也不走任何非官方通道", 2],
  ["website/faq/index.html", /支持个人聊天账号 4\.1 全版本/, "支持主流桌面聊天平台 4.1 全版本", 1],
  ["website/faq/index.html", /全部功能可用/g, "核心 AI 回复功能全部可用 (语音回复 / 天气 / 快递查询为专业·无限版专属)", 2],
  ["website/faq/index.html", /季卡约 8\.2 折/g, "季卡约 8.1 折起", 2],
  ["website/faq/index.html", /微客AI永不沉默/g, "微客AI 设计为不冷场", 0],
  ["website/faq/index.html", /客户侧永远看不到/g, "客户侧看不到", 0],

  // ===== terms =====
  ["website/terms/index.html", /功能与付费档一致/, "核心 AI 回复功能与付费档一致; 语音回复、天气、快递查询需专业版及以上", 1],
  ["website/terms/index.html", /不限总量，?每日不超过 2,000 条/g, "回复总量不设月度上限（单日不超过 2,000 条, 防脚本滥用）", 1],
  ["website/terms/index.html", /不挂接聊天平台内部协议/, "不使用任何非官方接口", 1],
  ["website/terms/index.html", /\u003eLEGAL\u003c/, "\u003e条款\u003c", 1],

  // ===== privacy =====
  ["website/privacy/index.html", /哪些信息永远只在本地/, "哪些信息只在本地保存", 1],
  ["website/privacy/index.html", /云端不存储你的聊天记录、知识库与素材/, "云端不保存你的聊天记录; 学习素材仅在你主动上传时, 存入你自己的账号", 1],
  ["website/privacy/index.html", /撤回同意[:：]你可以停止使用本软件并卸载；?未付费功能不涉及扣款。/, "撤回同意：停止使用并卸载本软件即可。", 1],
  ["website/privacy/index.html", /本软件面向经营者提供的经营工具，?不面向未成年人。/, "本软件是面向经营者提供的经营工具, 不面向未成年人。", 1],
  ["website/privacy/index.html", /Windows 系统级加密（DPAPI）/, "Windows 系统凭据保护机制", 1],

  // ===== refund =====
  ["website/refund/index.html", /,7天无理由/, "", 1],
  ["website/refund/index.html", /体验版无需付费，不涉及退款/, "体验版免费, 不涉及退款", 1],

  // ===== voice-rec =====
  ["website/voice-rec/index.html", /录一段您平常说话的声音，?AI 之后发语音就用您的声音/, "录一段您平常说话的声音, AI 之后发语音就用您的声音 (专业版 / 无限版可用)", 1],

  // ===== setup =====
  ["website/articles/weixin-auto-reply-setup/index.html", /\(全程图文\)/, "(分步教程)", 1],
  ["website/articles/weixin-auto-reply-setup/index.html", /全程本地处理, 聊天记录不上传任何第三方服务器/, "聊天记录保存在你自己的电脑上; 只有需要回复的那条消息, 会在生成回复的瞬间加密发给云端 AI, 服务器不留存", 1],
  ["website/articles/weixin-auto-reply-setup/index.html", /不读取聊天平台进程的内部数据/, "不读取聊天软件的内部数据", 1],
  ["website/articles/weixin-auto-reply-setup/index.html", /它看着聊天窗口画面, 出现新消息就/, "它留意着聊天窗口, 一来新消息就", 1],
  ["website/articles/weixin-auto-reply-setup/index.html", /AI 持续观察白名单会话的窗口画面/, "AI 持续留意白名单会话", 1],
  ["website/articles/weixin-auto-reply-setup/index.html", /客户侧永远看不到/g, "客户侧看不到", 0],
  ["website/articles/weixin-auto-reply-setup/index.html", /这是整个设置里最值钱的一步/, "这是整个设置里最容易被跳过、也最关键的一步", 1],
  ["website/articles/weixin-auto-reply-setup/index.html", /全功能可用/, "核心功能全可用", 1],
  ["website/articles/weixin-auto-reply-setup/index.html", /从机制上堵死/, "从机制上拦截", 0],

  // ===== voice 篇 =====
  ["website/articles/weixin-voice-to-text/index.html", /读的就是微信自带的?转写文字/g, "能直接理解语音消息的内容", 0],
  ["website/articles/weixin-voice-to-text/index.html", /它会触发微信自己的「转文字」, 再从屏幕上读出转写结果/, "它能直接理解语音消息的内容", 1],
  ["website/articles/weixin-voice-to-text/index.html", /聊天内容不上传第三方服务器/, "聊天记录不上传、服务器不留存; 仅生成回复瞬间加密传输", 1],
  ["website/articles/weixin-voice-to-text/index.html", /9 项核心能力/, "核心能力", 1],
  ["website/articles/weixin-voice-to-text/index.html", /与语音转写准不准解耦/, "不受语音转写准确率影响", 1],

  // ===== kefu 篇 (5种方案) =====
  ["website/articles/weixin-kefu-auto-reply/index.html", /实测对比/g, "全景盘点", 0],
  ["website/articles/weixin-kefu-auto-reply/index.html", /企业版聊天\(腾讯官方产品\)/, "企业版聊天 (官方企业产品)", 1],
  ["website/articles/weixin-kefu-auto-reply/index.html", /让 AI 持续观察聊天窗口的画面 —— 一旦画面里出现新消息/, "让 AI 留意聊天窗口 —— 一来新消息", 1],
  ["website/articles/weixin-kefu-auto-reply/index.html", /用键盘键入发到聊天窗/, "像本人打字一样回复到聊天窗", 0],

  // ===== comparison =====
  ["website/articles/auto-reply-software-comparison/index.html", /市面上所有工具按工作原理只有 5 类/, "主流工具按工作原理大致可归为 5 类", 1],
  ["website/articles/auto-reply-software-comparison/index.html", /低\(不碰内部数据\)/, "更接近本人在线操作 (不读聊天软件内部数据)", 1],
  ["website/articles/auto-reply-software-comparison/index.html", /AI 持续观察聊天窗口画面/, "AI 持续留意你指定的聊天窗口", 1],
  ["website/articles/auto-reply-software-comparison/index.html", /不挂协议/, "不使用非官方接口", 0],

  // ===== ban-risk (仅收敛自家机制句) =====
  ["website/articles/weixin-auto-reply-ban-risk/index.html", /持续观察(你|您)指定的聊天窗口画面/, "持续留意你指定的聊天窗口", 0],

  // ===== templates (合规: 删好评返现) =====
  ["website/articles/weixin-kefu-reply-templates/index.html", /给我个好评呀, 截图发我能领 3 元返现/, "这次购物满意的话, 欢迎晒单分享, 按店铺活动还能领小赠品哦", 1],
  ["website/articles/weixin-kefu-reply-templates/index.html", /三成左右/, "不小比例", 0],

  // ===== price =====
  ["website/articles/weixin-ai-kefu-price/index.html", /全部功能可用, 无需绑卡付费/, "核心功能全可用, 无需绑卡付费", 1],
  ["website/articles/weixin-ai-kefu-price/index.html", /所有档位功能一致, 区别只在额度——不会出现「低价档缺功能」的套路|所有档位功能一致, 区别只在额度——不会出现"低价档缺功能"的套路/, "核心 AI 回复功能各档一致, 区别主要在额度; 语音回复、天气、快递查询等增值功能按档位开放", 0],
  ["website/articles/weixin-ai-kefu-price/index.html", /季卡约 8 折/, "季卡约 8.1 折起", 1],
  ["website/articles/weixin-ai-kefu-price/index.html", /买前必看 12 个问题/, "买前必看 19 个问题", 1],

  // ===== after-hours =====
  ["website/articles/weixin-after-hours-reply/index.html", /—— 见文末「并用」。/, "—— 两者互补, 各管一段。", 1],
  ["website/articles/weixin-after-hours-reply/index.html", /全时段每条都接/, "名单内全时段每条都接", 1],
  ["website/articles/weixin-after-hours-reply/index.html", /全功能/, "核心功能", 0],

  // ===== free =====
  ["website/articles/free-wechat-auto-reply/index.html", /一个月「免费」掉的就是几百块流水/, "一个月「免费」掉的就是上千甚至几千块流水", 1],
  ["website/articles/free-wechat-auto-reply/index.html", /2026 年最划算的起步方式/, "2026 年更省心的起步方式", 1],
  ["website/articles/free-wechat-auto-reply/index.html", /≥10 条/, "满 10 条", 1],
  ["website/articles/free-wechat-auto-reply/index.html", /全功能可用/, "核心功能全可用", 1],

  // ===== taobao =====
  ["website/articles/taobao-seller-wechat-reply/index.html", /语音消息读取微信自带的?转写文字理解后文字回复/, "语音消息也能让 AI 直接理解内容后回复", 1],
  ["website/articles/taobao-seller-wechat-reply/index.html", /价格详解里有完整回本测算/, "价格详解里有回本思路", 1],
  ["website/articles/taobao-seller-wechat-reply/index.html", /全功能/, "核心功能", 0],

  // ===== weishang =====
  ["website/articles/weishang-auto-reply/index.html", /语音消息?读微信自带的?转写文字理解(内容)?(后)?(文字)?回复/, "语音消息也能让 AI 直接理解内容后回复", 0],
  ["website/articles/weishang-auto-reply/index.html", /回复节奏按真人打字习惯控制/, "回复节奏按真人打字习惯控制——但任何工具都不能替你保证合规, 关键是频率与内容, 详见《会不会封号》一文", 0],

  // ===== siyu =====
  ["website/articles/siyu-auto-reply-guide/index.html", /② 数据不出你的电脑: 聊天记录和知识资料留在本地, 不经第三方服务器中转/, "② 聊天记录留在你自己的电脑上: 只在生成回复的瞬间把待回复消息加密发给云端 AI, 服务器不留存; 学习资料默认也在本地", 1],
  ["website/articles/siyu-auto-reply-guide/index.html", /不读取聊天软件内部数据、不挂内部协议/, "不读取聊天软件内部数据、不使用非官方接口", 1],

  // ===== group =====
  ["website/articles/weixin-group-auto-reply/index.html", /企业微信群机器人\(合规最稳\)/, "企业微信群机器人 (完全官方支持)", 1],
  ["website/articles/weixin-group-auto-reply/index.html", /webhook 地址/, "群机器人接收地址", 1],
  ["website/articles/weixin-group-auto-reply/index.html", /用桌面工具做监听而不是代答/, "用桌面工具只提醒、不代答", 1],
  ["website/articles/weixin-group-auto-reply/index.html", /灰度建议/, "上手建议", 1],
  ["website/articles/weixin-group-auto-reply/index.html", /看屏幕、敲键盘\), 不碰协议层/, "本人键鼠操作), 不使用非官方接口", 1],

  // ===== faq-auto =====
  ["website/articles/weixin-faq-auto-answer/index.html", /客户问题八成是重复的/, "多数小店的经验: 客户问题大头是重复的", 1],
  ["website/articles/weixin-faq-auto-answer/index.html", /真正需要你动脑的问题不到两成/, "真正需要你动脑的问题只占少数", 1],
  ["website/articles/weixin-faq-auto-answer/index.html", /知识库是语义匹配不是关键词匹配/, "客户换着问法也能答上", 1],
  ["website/articles/weixin-faq-auto-answer/index.html", /从机制上堵死, 而不是靠 AI 小心/, "从机制上拦截, 而不是靠 AI 小心", 1],

  // ===== message-overload =====
  ["website/articles/weixin-message-overload/index.html", /主动权始终在你手里/, "主动权在你手里", 1],
];

// ===== 第二轮收尾 (HTML 实体原形核对后) =====
RULES.push(
  // 机制词残留: 挂接/进程/看屏幕 家族 (index/faq/ban/kefu 各处变体)
  [A, /不读取聊天平台进程的任何内部数据, 不挂接内部协议, 不读取内部日志/g, "不读取聊天软件的任何内部数据, 不使用任何非官方接口, 也不读内部日志", 0],
  [A, /不挂接(平台|内部|任何内部)协议/g, "不使用非官方接口", 0],
  [A, /看屏幕上的聊天窗口、用键盘键入文字/g, "在聊天窗口看消息、像本人一样打字回复", 0],
  [A, /看屏幕上的聊天窗口/g, "留意聊天窗口", 0],
  // 绝对化残留
  [A, /客户侧永不出现/g, "客户侧不出现", 0],
  [A, /额度耗尽永不沉默/g, "额度耗尽也有兜底", 0],
  [A, /绝不外流/g, "多重防外流", 0],
  [A, /就绝不再纠缠/, "就到此为止", 0],
  [A, /之后绝不再主动提/, "之后不再主动提", 0],
  [A, /客户听到的永远是稍等核实一下/, "客户听到的是稍等核实一下", 0],
  // 十分钟残留 (配置耗时语境; 时间差语境不动)
  [A, /全程十分钟/g, "全程十几分钟", 0],
  [A, /十分钟装好/g, "十几分钟装好", 0],
  [A, /十分钟配好/g, "十几分钟配好", 0],
  [A, /\(约十分钟\)/g, "(约十几分钟)", 0],
  [A, /和装普通软件一样, 十分钟\)/, "和装普通软件一样, 十几分钟)", 0],
  // 计数残留
  [A, /12 个买前最关心的问题/g, "19 个买前必看问题", 0],
  [A, /12 个买前必看问题/g, "19 个买前必看问题", 0],
  [A, /即买即用不占周窗口/, "即买即用, 不受每周额度限制", 0],
  // privacy 原形
  ["website/privacy/index.html", /云端<strong>不存储<\/strong>你的聊天记录、知识库与素材，也不保存你的经营数据副本。/, "云端<strong>不保存<\/strong>你的聊天记录, 也不保存你的经营数据副本; 学习素材仅在你主动上传时存入你自己的账号, 不对其他用户开放。", 1],
  // faq 残留变体
  ["website/faq/index.html", /不读取聊天平台内部日志/, "不读取内部日志", 0],
  // faq-auto 语义匹配原形
  ["website/articles/weixin-faq-auto-answer/index.html", /知识库是语义匹配不是关键词匹配/, "知识库认的是意思不是字眼", 1],
  // kefu 腾讯
  ["website/articles/weixin-kefu-auto-reply/index.html", /腾讯的官方"客服接口"/, "官方企业产品线的\"客服接口\"", 1],
  // templates 场景名
  ["website/articles/weixin-kefu-reply-templates/index.html", /场景: 催拍、好评、回头客/, "场景: 催拍、晒单、回头客", 1],
  // free meta 全功能试用
  [A, /全功能试用/g, "核心功能试用", 0],
  // voice 篇: 回文字口径更新 (语音回复已上线)
  ["website/articles/weixin-voice-to-text/index.html", /"text": "回文字。真人在电脑前也多半打字回复/, "\"text\": \"默认回文字 — 真人在电脑前也多半打字回复。开了语音回复(专业版·无限版专属)时, AI 还能用店主本人的克隆音色直接发语音。", 1],
  ["website/articles/weixin-voice-to-text/index.html", /没人因为收到文字而觉得失礼/, "收到文字回复也不会觉得失礼", 1],
  ["website/articles/weixin-voice-to-text/index.html", /微客AI在本地读取屏幕画面上的转写文字/, "微客AI能直接理解语音消息的内容", 1],
  // setup 人设名与 siyu 统一
  ["website/articles/weixin-auto-reply-setup/index.html", /是"爽快报价型"还是"热情型"/, "是\"爽快报价型\"还是\"热情介绍型\"", 1]
);

// ===== 第三轮收尾 (HTML 原形逐句核对) =====
RULES.push(
  [A, /不绑卡/g, "无需绑卡付费", 0],
  [A, /是否读取聊天平台内部数据 \/ 挂协议/g, "是否读取聊天软件内部数据 \/ 使用非官方接口", 0],
  [A, /不录音、不挂协议, 做的都是你亲手也能做的事/g, "不录音、不使用任何非官方接口, 做的都是你亲手也能做的事", 0],
  [A, /桌面 AI 助手读微信自己的转写结果, 不录音不碰协议/g, "桌面 AI 助手直接理解语音消息内容, 不录音、不使用非官方接口", 0],
  [A, /桌面 AI 助手读微信自己的转写结果/g, "桌面 AI 助手直接理解语音消息内容", 0],
  ["website/llms.txt", /聊天内容本地处理不上传第三方/, "聊天记录本地保存, 仅生成回复瞬间加密送云端处理、不留存", 1],
  ["website/articles/siyu-auto-reply-guide/index.html", /② <b>数据不出你的电脑<\/b>: 聊天记录和知识资料留在本地, 不经第三方服务器中转/, "② <b>聊天记录留在你自己的电脑<\/b>: 只在生成回复的瞬间把待回复消息加密发给云端 AI, 服务器不留存; 学习资料默认也在本地", 1],
  ["website/articles/weixin-group-auto-reply/index.html", /最稳的折中是用桌面工具做<b>监听<\/b>而不是代答/, "更稳妥的折中是用桌面工具<b>只提醒、不代答<\/b>", 1],
  ["website/articles/weixin-auto-reply-setup/index.html", /这是整个设置里<b>最值钱的一步<\/b>。/, "这是整个设置里<b>最容易被跳过、也最关键的一步<\/b>。", 1],
  ["website/articles/weixin-faq-auto-answer/index.html", /你省下的注意力可以全花在那两成真正值钱的问题上/, "你省下的注意力可以全花在剩下那部分真正值钱的问题上", 1],
  ["website/index.html", /这件事就再也不会被主动提起/, "这件事就不会再被主动提起", 1],
  ["website/articles/free-wechat-auto-reply/index.html", /7 天 500 条全功能免费试用/, "7 天 500 条核心功能免费试用", 1]
);

let ok = 0, miss = [];
const contents = new Map();
for (const f of ALL) contents.set(f, fs.readFileSync(f, "utf8"));

for (const [target, re, to, min] of RULES) {
  const files = target === A ? ALL : [target];
  let hits = 0;
  for (const f of files) {
    if (!contents.has(f)) { if (target !== A) miss.push("NOFILE " + f); continue; }
    const before = contents.get(f);
    const after = before.replace(re, to);
    if (after !== before) { hits += 1; contents.set(f, after); }
  }
  if (hits >= (min || 1)) ok++;
  else miss.push(`HITS=${hits} MIN=${min} ${String(re).slice(0, 70)}`);
}
for (const [f, s] of contents) {
  const cur = fs.readFileSync(f, "utf8");
  if (cur !== s) fs.writeFileSync(f, s, "utf8");
}
console.log("rules applied OK:", ok, "/", RULES.length);
console.log("MISS list (verify by hand):");
for (const m of miss) console.log("  -", m);
