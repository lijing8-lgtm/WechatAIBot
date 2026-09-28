-- 2026-09-28 渠道激活码销售体系 (老板 9/28 拍板: 激活码只对李攀一人开放)
-- 库: weikeai_license  |  前置: 无 (幂等检查由 runner 做, 本文件假定全新执行)
-- 回滚: DROP TABLE AgentOrders; ALTER TABLE ActivationCodes DROP INDEX IX_ActivationCodes_SourceOrderNo;
--       ALTER TABLE ActivationCodes DROP COLUMN SourceOrderNo;  (仅在无渠道数据时)

-- 1) 渠道采购单 (付款自动发卡的订单主体; 与零售 Orders 表隔离, 互不干扰)
CREATE TABLE IF NOT EXISTS `AgentOrders` (
  `Id` int NOT NULL AUTO_INCREMENT,
  `TradeNo` varchar(40) NOT NULL COMMENT '单号 AGENT-YYYYMMDDHHMMSS-6hex (虎皮椒 trade_order_id 同值)',
  `UserId` int NOT NULL COMMENT '采购的渠道用户 (Users.Id)',
  `AgentTag` varchar(40) NOT NULL COMMENT '渠道代号 (AGENT_ALLOWLIST 白名单映射, 如 lipan)',
  `Plan` varchar(20) NOT NULL COMMENT '卡型 (与 PLANS 同步: std/pro/unl × monthly/quarterly/yearly)',
  `Qty` int NOT NULL COMMENT '张数 (1~200)',
  `UnitPrice` decimal(10,2) NOT NULL COMMENT '拿货单价 (agent.js AGENT_PRICES)',
  `Amount` decimal(10,2) NOT NULL COMMENT '应付总额 = UnitPrice × Qty',
  `Status` varchar(20) NOT NULL DEFAULT 'PENDING' COMMENT 'PENDING/PAID/FAILED',
  `CreatedAt` datetime(6) NOT NULL,
  `PaidAt` datetime(6) DEFAULT NULL,
  PRIMARY KEY (`Id`),
  UNIQUE KEY `UX_AgentOrders_TradeNo` (`TradeNo`),
  KEY `IX_AgentOrders_UserId` (`UserId`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='渠道采购单(付款自动发卡)';

-- 2) 激活码加来源单号列 (渠道码据此反查所属采购单; 旧 CLI 发的码该列为 NULL)
ALTER TABLE `ActivationCodes`
  ADD COLUMN `SourceOrderNo` varchar(40) DEFAULT NULL COMMENT '来源采购单 (AGENT-…, 渠道码专属)',
  ADD KEY `IX_ActivationCodes_SourceOrderNo` (`SourceOrderNo`);
