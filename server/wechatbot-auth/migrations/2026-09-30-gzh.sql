-- 2026-09-30 公众号模块 P1 · auth 租户表 + 知识库表 (契约 docs/gzh-p1-contract-20260930.md §1)
-- ⚠ ECS 执行 (本地无 MySQL): mysql -u weikeai_license_user -p weikeai_license < 2026-09-30-gzh.sql
-- 库: weikeai_license  |  前置: 无
-- 幂等: CREATE TABLE IF NOT EXISTS, 可重复执行
-- 回滚: DROP TABLE GzhKb, GzhTenants;   (P1 新表, 仅无在网租户数据时)
-- 索引长度说明: UNIQUE (TenantId, Q(128)) 前缀 128 字符 = utf8mb4 下 512 字节 + INT 4 字节,
--   在 InnoDB DYNAMIC 行格式 (MySQL 8 默认) 3072 字节上限内, 安全。

-- 1) 公众号租户 (每会员 ≤5, 闸在应用层; UserId=0 = 自营号, 免闸免账)
CREATE TABLE IF NOT EXISTS `GzhTenants` (
  `Id` int NOT NULL AUTO_INCREMENT,
  `UserId` int NOT NULL COMMENT '归属会员 (Users.Id); 0=自营号(免闸免账)',
  `OriginalId` varchar(64) NOT NULL COMMENT 'gh_xxx, POST 路由键(ToUserName)',
  `Code` varchar(24) NOT NULL COMMENT 'GET 验签路径提示 /callback/<code> (验签 GET 无租户信息, 靠 path); 新建时 8 位 csprng 自动生成',
  `Name` varchar(64) NOT NULL DEFAULT '' COMMENT '租户显示名 (控制台)',
  `AppId` varchar(64) NOT NULL DEFAULT '' COMMENT '可选(备用 image/异步链), P1 快照不外发',
  `AppSecretCipher` text NULL COMMENT 'aes-256-gcm(key=env GZH_SECRET_KEY 32B base64), base64(iv):base64(tag):base64(cipher); 任何 API/快照绝不回传明文或密文',
  `MsgToken` varchar(64) NOT NULL COMMENT '开发者平台消息 Token (验签用, 快照内发给桥 —— 桥的工作前提)',
  `Status` tinyint NOT NULL DEFAULT 1 COMMENT '1=active 0=停用 (删除置 0, 快照只取 1)',
  `ConfigJson` text NULL COMMENT '租户 config 形状见契约 §2 (system_prompt/subscribe_text/human_keys/kefu_*/fallbacks/default_fallback/industry/image_note)',
  `KbVersion` int NOT NULL DEFAULT 1 COMMENT '发布计数 (快照版本一致性用; kb 增删不自动 bump, 发布是显式动作)',
  `CreateTime` datetime NOT NULL DEFAULT CURRENT_TIMESTAMP,
  `UpdateTime` datetime NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
  PRIMARY KEY (`Id`),
  UNIQUE KEY `UX_GzhTenants_OriginalId` (`OriginalId`),
  UNIQUE KEY `UX_GzhTenants_Code` (`Code`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='公众号P1租户';

-- 2) 租户知识库 (每租户 ≤2000 条, 闸在应用层; 桥检索池, 与行业包同分池)
CREATE TABLE IF NOT EXISTS `GzhKb` (
  `Id` int NOT NULL AUTO_INCREMENT,
  `TenantId` int NOT NULL,
  `Q` varchar(500) NOT NULL COMMENT '应用层限 ≤500 字符',
  `A` text NOT NULL COMMENT '应用层限 ≤2000 字',
  `Keywords` varchar(500) NOT NULL DEFAULT '' COMMENT '逗号/空格分隔 → 桥解析为数组; 应用层限 ≤500',
  `Priority` int NOT NULL DEFAULT 0 COMMENT '预留同分排序',
  `CreateTime` datetime NOT NULL DEFAULT CURRENT_TIMESTAMP,
  `UpdateTime` datetime NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
  PRIMARY KEY (`Id`),
  KEY `IX_GzhKb_TenantId` (`TenantId`),
  UNIQUE KEY `UX_GzhKb_TenantId_Q` (`TenantId`, `Q`(128)) COMMENT '防同租户重复灌; 跨租户可同名'
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='公众号P1知识库';
