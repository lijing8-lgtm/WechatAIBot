-- 2026-10-01 公众号租户表扩展企业微信(微信客服)通道 (qywx 租户复用 GzhTenants 行, Kind='qywx')
-- ⚠ ECS 执行 (本地无 MySQL): mysql -u weikeai_license_user -p weikeai_license < 2026-10-01-gzh-qy.sql
-- 库: weikeai_license  |  前置: 2026-09-30-gzh.sql (GzhTenants 表存在)、2026-09-30-gzh-channels.sql 均可 (本文件不依赖 channels)
-- 语义: Kind='qywx' 时 OriginalId=corpid(ww 开头)、MsgToken=回调 Token、AppSecretCipher=gzhEncrypt(自建应用 secret)、
--       AppId 留空、agentid 存 ConfigJson.qy_agentid; 新列 QyAesKey=EncodingAESKey(43 位)。存量行 Kind 默认 'gzh' 行为不变。
-- 幂等: 可反复执行。MySQL 8 的 ALTER TABLE ADD COLUMN 不支持 IF NOT EXISTS →
--   查 information_schema.COLUMNS 做守卫, 列不存在才拼 ALTER, PREPARE/EXECUTE 动态执行。
--   写法照 2026-09-30-gzh-channels.sql: 为何不用存储过程包裹 —— mysql 客户端在批处理 (mysql < 文件) 下同样按 ';' 断句,
--   多语句 BEGIN...END 过程体不配 DELIMITER 就是语法错误; 而下面 SET→PREPARE 三步每条都是独立单语句,
--   无内部断句冲突 —— 等价于"过程守卫"模式且零 DELIMITER, 可反复执行。两列各自独立守卫, 任一已存在不影响另一列补齐。
-- 回滚: ALTER TABLE GzhTenants DROP COLUMN QyAesKey; ALTER TABLE GzhTenants DROP COLUMN Kind;
--   (仅当 API/桥/后台都已退回无 qywx 版本时; 删 Kind 会丢租户类型信息, 谨慎)

SET @gzh_tenants_kind_exists := (
  SELECT COUNT(*) FROM information_schema.COLUMNS
  WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'GzhTenants' AND COLUMN_NAME = 'Kind'
);

SET @gzh_tenants_kind_ddl := IF(
  @gzh_tenants_kind_exists = 0,
  'ALTER TABLE `GzhTenants` ADD COLUMN `Kind` varchar(8) NOT NULL DEFAULT ''gzh'' COMMENT ''租户类型: gzh=公众号 qywx=企业微信(微信客服); 存量默认 gzh, 建后不可改''',
  'DO 0' -- 列已存在: DO 是 PREPARE 白名单内的空操作, 不产生结果集
);

PREPARE gzh_tenants_kind_stmt FROM @gzh_tenants_kind_ddl;
EXECUTE gzh_tenants_kind_stmt;
DEALLOCATE PREPARE gzh_tenants_kind_stmt;

SET @gzh_tenants_qyaes_exists := (
  SELECT COUNT(*) FROM information_schema.COLUMNS
  WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'GzhTenants' AND COLUMN_NAME = 'QyAesKey'
);

SET @gzh_tenants_qyaes_ddl := IF(
  @gzh_tenants_qyaes_exists = 0,
  'ALTER TABLE `GzhTenants` ADD COLUMN `QyAesKey` varchar(64) NOT NULL DEFAULT '''' COMMENT ''企业微信 EncodingAESKey(43位), 仅 Kind=qywx 有意义; gzh 行留空''',
  'DO 0'
);

PREPARE gzh_tenants_qyaes_stmt FROM @gzh_tenants_qyaes_ddl;
EXECUTE gzh_tenants_qyaes_stmt;
DEALLOCATE PREPARE gzh_tenants_qyaes_stmt;
