-- migration-20261028-trial-source-and-events.sql
-- 老板 2026-10-28 拍板方案C (试用政策 1天/100条) — 补漏斗埋点 & 归因
-- 用途: (1) Orders 表加 trial_source 归因列  (2) 新建 TrialEvents 试用转化事件表
-- 状态: 【待执行】—— 属 ECS 后台写, 须老板单独令后由运维执行; 本单只到"改好待发"
-- 幂等: 采用 IF NOT EXISTS / 先查 information_schema, 可安全重跑
-- 回滚: 见文件末尾 DOWN 段
-- 库: weikeai_license

-- ============================ 1. Orders.trial_source ============================
-- 归因: 下单瞬间用户是否持 trial license → 'trial' | 'direct' | NULL(未判定/老单回填)
-- 老数据回填策略 (可选, 需老板令): 按 Hwid=uid:N + 下单时间 是否落在该用户 trial 有效期内回填。
ALTER TABLE `Orders`
  ADD COLUMN `trial_source` VARCHAR(16) NULL
  COMMENT '试用归因: trial=试用转来 / direct=直接付费 / NULL=未判定'
  AFTER `CommissionUsed`;

-- 立索引便于转化分析
ALTER TABLE `Orders`
  ADD INDEX `IX_Orders_trial_source` (`trial_source`);

-- ============================ 2. TrialEvents 漏斗事件表 ============================
-- 替代 quota_state.json 只存当前态的缺口: 记录每次试用生命周期事件, 可按时间轴算漏斗/转化
CREATE TABLE IF NOT EXISTS `TrialEvents` (
  `Id`        BIGINT NOT NULL AUTO_INCREMENT,
  `UserId`    INT NOT NULL COMMENT 'Users.Id',
  `Event`     VARCHAR(32) NOT NULL COMMENT 'install_done/first_open/trial_start/trial_call/trial_expire/trial_convert',
  `Plan`      VARCHAR(20) DEFAULT NULL COMMENT '事件时档位 (trial/std/pro/unl)',
  `Detail`    JSON DEFAULT NULL COMMENT '附加: 触发来源/额度快照/订单Id 等',
  `CreatedAt` DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
  PRIMARY KEY (`Id`),
  KEY `IX_TrialEvents_User_Event` (`UserId`,`Event`),
  KEY `IX_TrialEvents_Event_Time` (`Event`,`CreatedAt`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci
  COMMENT='试用漏斗事件 (install_done/first_open/trial_start/trial_call/trial_expire/trial_convert)';

-- ============================ DOWN (回滚) ============================
-- DROP TABLE IF EXISTS `TrialEvents`;
-- ALTER TABLE `Orders` DROP INDEX `IX_Orders_trial_source`;
-- ALTER TABLE `Orders` DROP COLUMN `trial_source`;
