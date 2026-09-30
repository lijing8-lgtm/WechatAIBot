-- 2026-09-30 公众号知识库加「渠道」维度 (三端一脑第一步: 条目按渠道发布。gzh=公众号, qywx=企业微信 预留)
-- ⚠ ECS 执行 (本地无 MySQL): mysql -u weikeai_license_user -p weikeai_license < 2026-09-30-gzh-channels.sql
-- 库: weikeai_license  |  前置: 2026-09-30-gzh.sql 已执行 (GzhKb 表存在)
-- 幂等: 可反复执行。MySQL 8 的 ALTER TABLE ADD COLUMN 不支持 IF NOT EXISTS →
--   查 information_schema.COLUMNS 做守卫, 列不存在才拼 ALTER, PREPARE/EXECUTE 动态执行。
--   为何不用存储过程包裹: mysql 客户端在批处理 (mysql < 文件) 下同样按 ';' 断句,
--   多语句 BEGIN...END 过程体不配 DELIMITER 就是语法错误; 而下面 SET→PREPARE 三步每条
--   都是独立单语句, 无内部断句冲突 —— 等价于"过程守卫"模式且零 DELIMITER, 可反复执行。
-- 回滚: ALTER TABLE GzhKb DROP COLUMN Channels;   (仅当 API/桥/后台都已退回无渠道版本时)

SET @gzh_channels_exists := (
  SELECT COUNT(*) FROM information_schema.COLUMNS
  WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'GzhKb' AND COLUMN_NAME = 'Channels'
);

SET @gzh_channels_ddl := IF(
  @gzh_channels_exists = 0,
  'ALTER TABLE `GzhKb` ADD COLUMN `Channels` varchar(32) NOT NULL DEFAULT ''gzh'' COMMENT ''发布渠道: gzh=公众号 qywx=企业微信(预留), 逗号分隔''',
  'DO 0' -- 列已存在: DO 是 PREPARE 白名单内的空操作, 不产生结果集
);

PREPARE gzh_channels_stmt FROM @gzh_channels_ddl;
EXECUTE gzh_channels_stmt;
DEALLOCATE PREPARE gzh_channels_stmt;
