# 微客AI SEO 执行日志

> 方案见 `docs/SEO-启动方案-20260912.md`。本文件只记执行结果与证据，按时间倒序追加。

---

## 2026-09-12 BitBrowser 多平台文章发布（批次C 站外分发第一批）

> 链路：`D:\workbuddy\2026-07-28-20-35-17\seo-automation-plan\scripts\`（交接文档 HANDOVER-BitBrowser发布脚本-2026-09-12.md）
> 我的执行脚本 `publish_weikeai_20260912.py`（带配额记账）+ 一组 check_/toutiao_* 辅助脚本；配额账本 `scripts/logs/weikeai_quota_ledger.jsonl`，结果 `logs/weikeai_20260912_results.json`
> 文章 5 篇在 `D:\workbuddy\2026-07-28-20-35-17\seo-backlinks\2026-08-23\微客AI助手\`（02/03/04=知乎，05=CSDN，06=头条）+ 封面 weikeai-cover.png (1200×630)

### ✅ CSDN：真·公开发布成功（今天唯一实锤公开可见）
- 文章「微信私域自动回复的三种技术实现对比：协议注入、Hook、桌面视觉模拟」
- 成功 URL：`https://mp.csdn.net/mp_blog/creation/success/165016340`（与历史两次真成功同模式）
- 公开页复核：`blog.csdn.net/jingli9/article/details/165016340` HTTP 200，标题对，**dingdang.asia 外链在**，微客AI助手名称在
- 用 `publish_csdn_md_v3`（标题34字/正文827字长度校验过），标签自动选了教育电商/阿里云/程序员创富（脚本硬编码，不贴切但无碍）

### ⚠️ 头条：发布受理成功，审核中（历史20轮死关首次突破）
- 文章「微信消息回不过来怎么办？这款桌面AI助手让自动回复不再像机器人」（标题31字≥25门槛）
- 作品管理列表实锤：「09-12 03:03 审核中 · 首发 · 修改 · 删除作品」
- **突破原因**（当年20轮全败的三根因这次全修）：①标题≥25字（当年24字导致按钮disabled，被误判为遮挡问题）②真实鼠标坐标点击（JS click 点不动字节系组件；本地上传按钮 (705,289) 与 round17c 成功坐标一致）③封面图经 file chooser 上传成功（bodyImgs=2）
- 待复查：审核通过后公开页可见性（头条审核一般几分钟~几小时）

### ⚠️ 知乎：3 篇已入账但疑似卡审核（未公开可见，不重发）
- 3 篇专栏全部走完发布流程，拿到文章 ID：p/2081936629904717277、p/2081936978577309933、p/2081937324544471180
- 铁证状态：/p/{id}/edit 编辑页全部存活且内容在、无删除通知；但 内容管理列表（共10条，全是08-27~09-07旧文）里没有它们、匿名公开页「荒原」
- 判定：**审核中**（账号 8/24 有禁言记录「系统检测到多次违规」，新内容走先审后发属正常）。**不要重发**（会重复），1~2 天后复查 `creator/manage/creation/all` 状态列
- 对照组：8 月老文 p/2080289311463829997 匿名可见 → 荒原不是登录墙，是内容不可见

### 配额记账（9/12）
- open 3 次：zhihu(1) + csdn-toutiao 共用profile(2)。close 全部收窗。剩余 ~17 次
- 踩坑记录：Python stdout 重定向后台跑会攒缓冲，看进度要靠 ledger 文件和 BitBrowser 进程；头条 file chooser 必须真实鼠标点击才触发（JS click 无效，复现 round17c 结论）

---

## 2026-09-12 搜狗资源平台（手机号账号 159***）✅ 全部完成

### ⚠ 生产修复（老板批准）：nginx 80 端口缺陷补 301
- **发现**：`/etc/nginx/conf.d/dingdang.asia.conf` 的 80 端口块只有 acme-challenge include，无 root 无跳转 → http 流量半残（http://dingdang.asia/microai/ 404，首页命中默认块内容还是错的），搜狗验证因此失败（它查 http URL）
- **改动**：80 块内加一行 `return 301 https://$host$request_uri;`（acme include 在 return 前不受影响；LE HTTP-01 官方允许跟随 301，且 443 块同样有 acme include）
- 备份 `dingdang.asia.conf.bak-20260912_http301`；`nginx -t` 过 → reload
- **验证**：http 首页/microai/全 301 → https 200；https 200 不变
- 此修复对百度/必应爬虫同样是根治（此前 http 404 是全引擎隐患）
### ✅ 添加站点 + 验证
- 添加网站表单坑：域名填 `.site-adr input` 那个框（页面另有一个 el-input 是干扰项）；格式=纯域名不带 http(s):// 前缀（报错文案「不以http(s)://开头」）
- 站点 sid=75666337；验证文件 `sogousiteverification.txt` 内容=校验码 `wUy1kLspSH`（6小时有效，下载接口需页面内 fetch 带 cookie，curl 带 cookie 仍 302）
- 文件 scp 到 ECS 根 → 修完 nginx → 「完成验证」→ 状态**已验证根目录** ✅
### ✅ 资源收录 URL 提交
- 搜狗**不支持 sitemap 文件**（页面明示），走 URL 提交：4 条官网 URL 填入（Playwright fill 成功）→ 图形验证码老板人肉识别 + 点提交 → 表单清空无报错 = 受理 ✅

## 2026-09-12 必应 Webmaster Tools + IndexNow（全部完成 ✅）

### ✅ 站点验证
- 老板 Microsoft 账号登录（账号下已有 aijpjobs.com / tool.aijpjobs.com）
- Add site `https://dingdang.asia/` → XML 文件验证：`BingSiteAuth.xml`（user=23B6BFE975CF5CF1CB06AF4C3D9B15AB）由 AI scp 到 ECS `/var/www/dingdang.asia/`，curl 200 内容一致 → 平台点 Verify **通过**（站点已进站点列表）
### ✅ Sitemap 提交
- `https://dingdang.asia/sitemap.xml` → 状态 **Submitted - Processing**（Submit 后弹窗关闭，表格出现该条）
### ⏭ URL Submission 页
- 新站无配额，页面只有 "No pages found" 无表单 → 跳过（sitemap 已覆盖）
### ✅ IndexNow 即时推送（覆盖 Bing/Yandex/Naver/Seznam）
- 密钥 `b6db67ebf5e5e227b3238c3383e386d9`，密钥文件 `https://dingdang.asia/b6db67ebf5e5e227b3238c3383e386d9.txt`（curl 200）
- POST api.indexnow.org 4 条 URL（同百度那 4 条）→ **HTTP 200 接受**
- 复用：以后新文章发布后，同样 POST 一次即可（密钥和文件长期有效）
### 自动化备忘
- 必应的合成点击大多也被拒（Playwright click 超时），但 evaluate JS click 有效（Verify/Submit 都是这么点的）；「Submit sitemap」那次 Playwright click 意外成功——说明本机 IAB 输入桥是间歇性坏，每次先试 Playwright、失败立刻换 evaluate

---

## 2026-09-12 百度搜索资源平台（账号 sunnyAlex88）

### ✅ 核心：官网 4 条 URL 已推送百度（API 提交）
- dingdang.asia **已在本账号验证过**（站点管理可见，验证文件 `baidu_verify_codeva-PW6VODHQQ6.html` 在 ECS 根目录，curl 200）——免验证直接提交
- API 接口：`http://data.zz.baidu.com/urls?site=https://dingdang.asia&token=YnBq9ycxp6jwWBpU`（token 在普通收录页可见）
- 推送 4 条（`/tmp/weikeai_urls.txt`）：
  - https://dingdang.asia/microai/
  - https://dingdang.asia/microai/features/
  - https://dingdang.asia/microai/faq/
  - https://dingdang.asia/microai/articles/weixin-kefu-auto-reply/
- **返回：`{"remain":6,"success":4}`**（API+手动共享配额每日 10 条，sitemap 配额独立）
- 数据面板佐证零收录基线：展现量 0 / 点击量 0 / 索引量无数据

### ⛔ sitemap 提交：被配额卡住，配额提升被百度备案校验卡住（进行中，非本方可解）
- sitemap 页显示「今日提交上限：0条」，页面提示：**填写主体备案号可提高每日提交上限**
- 站点属性 → 主体备案号：未填写。填入 `沪ICP备2026030933号`（官网页脚为 沪ICP备2026030933号**-2**，-2 是域名编号，主体号不带后缀）后确定，百度返回：
  > 「暂未查到您网站的备案信息。如您的网站已备案，可通过"反馈中心"-"填写备案号"提交反馈，提供相应证明材料后完成备案设置。」
- 判断：**备案号是 2026 年新下发的，工信部→百度的备案库同步未完成**（新备案同步延迟数周~数月属常态），非号码错误（号码以老板备案证书为准，页脚 10 位数字格式也偏新，已提醒老板核对证书）
- 后续三条路（等老板拍板，不急）：
  1. 等 MIIT→百度同步（零操作，定期回来重试填备案号）
  2. 「反馈中心」提交备案号反馈+证明材料（老板人工，需上传备案证书，审核数天）
  3. 站点属性「关联主体」（账号级实名主体，同样老板人工）

### 自动化坑（复用价值）
- 本会话 IAB 的 CUA 输入桥失效（对照实验：点击输入框 activeElement 不变）→ 所有真实点击只能老板代点；Playwright `fill`/`evaluate` 正常
- 百度平台弹窗只认 `isTrusted` 事件：JS click / 完整鼠标事件序列派发 / jQuery trigger 全部无效
- 平台页面导航普遍 >10s 超时，goto 超时后等 2~3s 再读快照即可（页面其实已加载）
- 微客AI官网4页在百度数据面板「索引量」暂无数据（预期，推送后 1~2 周观察）

### 下次复查（每周）
- `site:dingdang.asia` 百度/必应/搜狗收录数；索引量页面看 /microai/ 是否进索引
- 新文章发布后：先 API 推送（当日配额内），再补 sitemap（若配额已解锁）
