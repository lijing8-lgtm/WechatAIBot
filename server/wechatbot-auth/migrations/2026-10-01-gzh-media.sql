-- 2026-10-01 发送素材库 (老板令「发送文件功能对齐微客AI助手」): 每租户一份「可发送资料库」,
--   AI 在客户索要资料时按清单命中并追加 [SEND_FILE:文件名] 标记, 桥侧上传企微临时素材后以
--   file/image 消息发给客户 (微信客服 send_msg 支持 image/file)。
-- 语义对齐桌面端: 每租户 ≤10 个素材、≤10MB/文件、场景说明 KbQ ≤60 字 (客户没点名时 AI 据此匹配);
--   物理隔绝学习素材外发 —— 本表只存显式加入发送库的文件, 与知识库解析互不影响。
-- 存储: 文件内容直接存 DB (LONGTEXT base64)。素材是低频小文件 (≤10MB), 沿用"随租户一份库"
--   比引入对象存储简单且天然备份; 快照只下发元数据 (Id/Filename/Kind/KbQ), base64 走内网单取口。
-- ⚠ ECS 执行 (本地无 MySQL): mysql -u weikeai_license_user -p weikeai_license < 2026-10-01-gzh-media.sql
-- 幂等: CREATE TABLE IF NOT EXISTS。回滚: DROP TABLE GzhMedia;

CREATE TABLE IF NOT EXISTS `GzhMedia` (
  `Id` bigint NOT NULL AUTO_INCREMENT,
  `TenantId` bigint NOT NULL,
  `Filename` varchar(200) NOT NULL COMMENT '展示/匹配用文件名 (AI 只准引用清单里的文件名)',
  `Kind` varchar(8) NOT NULL DEFAULT 'file' COMMENT 'image|file (决定微信客服消息类型)',
  `KbQ` varchar(120) NOT NULL DEFAULT '' COMMENT '场景说明 (客户没点名时 AI 据此匹配, ≤60 字)',
  `MimeType` varchar(100) NOT NULL DEFAULT '',
  `SizeBytes` int NOT NULL DEFAULT 0,
  `ContentMd5` char(32) NOT NULL DEFAULT '',
  `ContentB64` longtext NOT NULL COMMENT 'base64 文件内容 (≤10MB 原文件)',
  `CreatedAt` datetime NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (`Id`),
  KEY `idx_tenant` (`TenantId`),
  UNIQUE KEY `uniq_tenant_file` (`TenantId`, `Filename`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COMMENT='租户发送素材库 (2026-10-01)';
