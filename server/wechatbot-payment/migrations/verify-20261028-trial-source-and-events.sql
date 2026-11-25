-- verify-20261028-trial-source-and-events.sql
-- 方案C 埋点改造 — read-only 实证方案 (改前/改后对照)
-- 状态: 【待执行】—— 全部为 SELECT, 不改库; 须老板令后由运维在 ECS 上跑
-- 库: weikeai_license
-- 用法: 迁移前跑【改前】段留基线; 迁移后跑【改后】段比对

-- ============================================================
-- 【改前】基线 (迁移执行前先跑, 归档为 before.txt)
-- ============================================================
-- B1. Orders 是否已含 trial_source (期望: 0 行 = 尚未改造)
SELECT COLUMN_NAME, DATA_TYPE, IS_NULLABLE
FROM information_schema.COLUMNS
WHERE TABLE_SCHEMA = 'weikeai_license' AND TABLE_NAME = 'Orders'
  AND COLUMN_NAME = 'trial_source';

-- B2. TrialEvents 是否已存在 (期望: 0 行 = 尚未建表)
SELECT TABLE_NAME
FROM information_schema.TABLES
WHERE TABLE_SCHEMA = 'weikeai_license' AND TABLE_NAME = 'TrialEvents';

-- B3. 现有 Orders 总单量与付费分布 (基线)
SELECT COUNT(*) AS orders_total,
       SUM(CASE WHEN Status = 'paid' THEN 1 ELSE 0 END) AS paid_cnt
FROM `Orders`;

-- ============================================================
-- 【改后】验证 (迁移执行后跑, 归档为 after.txt)
-- ============================================================
-- A1. trial_source 列已建 (期望: 1 行, VARCHAR(16), YES)
SELECT COLUMN_NAME, DATA_TYPE, IS_NULLABLE
FROM information_schema.COLUMNS
WHERE TABLE_SCHEMA = 'weikeai_license' AND TABLE_NAME = 'Orders'
  AND COLUMN_NAME = 'trial_source';

-- A2. IX_Orders_trial_source 索引已建 (期望: 1 行)
SELECT INDEX_NAME, COLUMN_NAME
FROM information_schema.STATISTICS
WHERE TABLE_SCHEMA = 'weikeai_license' AND TABLE_NAME = 'Orders'
  AND INDEX_NAME = 'IX_Orders_trial_source';

-- A3. TrialEvents 表已建, 结构与注释核对 (期望: 6 列)
SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE
FROM information_schema.COLUMNS
WHERE TABLE_SCHEMA = 'weikeai_license' AND TABLE_NAME = 'TrialEvents'
ORDER BY ORDINAL_POSITION;

-- A4. 归因分布 (改后新单 trial_source 是否落值; 老单允许 NULL)
SELECT trial_source, COUNT(*) AS cnt
FROM `Orders`
GROUP BY trial_source
ORDER BY cnt DESC;

-- A5. TrialEvents 事件漏斗 (改后按事件计数, 核对是否真在写)
SELECT Event, COUNT(*) AS cnt, MIN(CreatedAt) AS first_seen, MAX(CreatedAt) AS last_seen
FROM `TrialEvents`
GROUP BY Event
ORDER BY cnt DESC;

-- A6. 单用户漏斗样例 (取最近活跃 uid, 按时间轴看 install_done→first_open→trial_start→trial_call/expire→trial_convert)
SELECT UserId, Event, Plan, Detail, CreatedAt
FROM `TrialEvents`
WHERE UserId = (SELECT UserId FROM `TrialEvents` ORDER BY CreatedAt DESC LIMIT 1)
ORDER BY CreatedAt;

-- ============================================================
-- 判定口诀 (改前 vs 改后逐项 diff):
--   B1 有 0 行 → A1 有 1 行  ✓
--   B2 有 0 行 → A3 有 6 列  ✓
--   A4 中出现 trial / direct 落值      ✓ (归因生效)
--   A5 中 install_done/first_open/trial_start/trial_call 计数 > 0 ✓ (埋点生效)
--   A6 单用户事件按 CreatedAt 递增且事件链自洽 ✓ (时间链自洽)
-- ============================================================
