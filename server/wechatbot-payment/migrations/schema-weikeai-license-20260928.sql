-- weikeai_license 全库 schema (mysqldump 等价, 2026-09-28 从生产导出)
-- 生成: dump-schema.js | 用途: 灾备重建/新环境初始化 (只含结构, 不含数据)

SET NAMES utf8mb4;
SET FOREIGN_KEY_CHECKS = 0;

CREATE TABLE `ActivationCodes` (
  `Id` int NOT NULL AUTO_INCREMENT,
  `Code` varchar(32) NOT NULL,
  `Plan` varchar(20) NOT NULL COMMENT '兑换后开通的套餐 (与 PLANS 同步: std/pro/unl × monthly/quarterly/yearly)',
  `Status` varchar(20) NOT NULL DEFAULT 'UNUSED',
  `UsedByUserId` int DEFAULT NULL COMMENT '兑换用户',
  `UsedAt` datetime(6) DEFAULT NULL,
  `BatchNote` varchar(100) DEFAULT NULL COMMENT '批次备注 (渠道/用途)',
  `CreatedAt` datetime(6) NOT NULL,
  `SourceOrderNo` varchar(40) DEFAULT NULL COMMENT '来源采购单 (AGENT-…, 渠道码专属)',
  PRIMARY KEY (`Id`),
  UNIQUE KEY `UX_ActivationCodes_Code` (`Code`),
  KEY `IX_ActivationCodes_Status` (`Status`),
  KEY `IX_ActivationCodes_SourceOrderNo` (`SourceOrderNo`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='激活码卡密(渠道卡/补偿卡)';

CREATE TABLE `AgentOrders` (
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
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='渠道采购单(付款自动发卡)';

CREATE TABLE `Commissions` (
  `Id` int NOT NULL AUTO_INCREMENT,
  `UserId` int NOT NULL COMMENT '推荐人',
  `FromUserId` int NOT NULL COMMENT '买家(被推荐人)',
  `OrderId` int NOT NULL COMMENT '来源订单',
  `Rate` decimal(5,2) NOT NULL COMMENT '0.20 首单 / 0.10 续费',
  `Amount` decimal(10,2) NOT NULL COMMENT '佣金 = 订单实付 × Rate',
  `Status` varchar(20) NOT NULL DEFAULT 'FROZEN' COMMENT 'FROZEN 冻结 / AVAILABLE 可用 / REVERSED 退款冲销',
  `UnlockAt` datetime(6) DEFAULT NULL COMMENT '解冻时间 = PaidAt + 7天',
  `CreatedAt` datetime(6) NOT NULL,
  PRIMARY KEY (`Id`),
  UNIQUE KEY `UX_Commissions_OrderId` (`OrderId`),
  KEY `IX_Commissions_User_Status` (`UserId`,`Status`),
  CONSTRAINT `FK_Commissions_Orders` FOREIGN KEY (`OrderId`) REFERENCES `Orders` (`Id`),
  CONSTRAINT `FK_Commissions_Users` FOREIGN KEY (`UserId`) REFERENCES `Users` (`Id`)
) ENGINE=InnoDB AUTO_INCREMENT=11 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='推荐佣金账本(append-only)';

CREATE TABLE `Heartbeats` (
  `Id` int NOT NULL AUTO_INCREMENT,
  `LicenseId` int NOT NULL,
  `Hwid` varchar(64) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
  `WechatVersion` varchar(20) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
  `LlmProvider` varchar(20) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
  `TriggerCount` int NOT NULL,
  `ReplyCount` int NOT NULL,
  `KbHitCount` int NOT NULL,
  `RecordedAt` datetime(6) NOT NULL,
  PRIMARY KEY (`Id`),
  KEY `IX_Heartbeats_LicenseId` (`LicenseId`),
  CONSTRAINT `FK_Heartbeats_Licenses_LicenseId` FOREIGN KEY (`LicenseId`) REFERENCES `Licenses` (`Id`) ON DELETE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

CREATE TABLE `Licenses` (
  `Id` int NOT NULL AUTO_INCREMENT,
  `LicenseKey` varchar(36) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci NOT NULL,
  `UserId` int NOT NULL,
  `Plan` varchar(20) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci NOT NULL,
  `ActivatedAt` datetime(6) NOT NULL,
  `ExpiresAt` datetime(6) NOT NULL,
  `Hwid` varchar(64) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
  `ReferralCode` varchar(64) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
  `Revoked` tinyint(1) NOT NULL,
  PRIMARY KEY (`Id`),
  UNIQUE KEY `IX_Licenses_LicenseKey` (`LicenseKey`),
  KEY `IX_Licenses_UserId` (`UserId`),
  CONSTRAINT `FK_Licenses_Users_UserId` FOREIGN KEY (`UserId`) REFERENCES `Users` (`Id`) ON DELETE CASCADE
) ENGINE=InnoDB AUTO_INCREMENT=17 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

CREATE TABLE `Orders` (
  `Id` int NOT NULL AUTO_INCREMENT,
  `HupijiaoTradeNo` varchar(64) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci NOT NULL,
  `LocalTradeNo` varchar(64) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci NOT NULL,
  `LicenseId` int DEFAULT NULL,
  `Plan` varchar(20) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci NOT NULL,
  `Amount` decimal(65,30) NOT NULL,
  `Status` varchar(20) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci NOT NULL,
  `CreatedAt` datetime(6) NOT NULL,
  `PaidAt` datetime(6) DEFAULT NULL,
  `RefundedAt` datetime(6) DEFAULT NULL,
  `Hwid` varchar(64) DEFAULT NULL,
  `CommissionUsed` decimal(10,2) DEFAULT NULL COMMENT '本单用佣金抵扣的金额',
  PRIMARY KEY (`Id`),
  UNIQUE KEY `IX_Orders_LocalTradeNo` (`LocalTradeNo`),
  KEY `IX_Orders_HupijiaoTradeNo` (`HupijiaoTradeNo`),
  KEY `IX_Orders_LicenseId` (`LicenseId`),
  KEY `IX_Orders_Hwid` (`Hwid`),
  CONSTRAINT `FK_Orders_Licenses_LicenseId` FOREIGN KEY (`LicenseId`) REFERENCES `Licenses` (`Id`)
) ENGINE=InnoDB AUTO_INCREMENT=51 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

CREATE TABLE `PayoutRequests` (
  `Id` int NOT NULL AUTO_INCREMENT,
  `UserId` int NOT NULL,
  `Amount` decimal(10,2) NOT NULL,
  `Status` varchar(20) NOT NULL DEFAULT 'PENDING' COMMENT 'PENDING/PAID/REJECTED',
  `RequestedAt` datetime(6) NOT NULL,
  `ProcessedAt` datetime(6) DEFAULT NULL,
  `Note` varchar(200) DEFAULT NULL COMMENT '微信转账凭证号/驳回原因',
  PRIMARY KEY (`Id`),
  KEY `IX_PayoutRequests_User_Status` (`UserId`,`Status`),
  CONSTRAINT `FK_PayoutRequests_Users` FOREIGN KEY (`UserId`) REFERENCES `Users` (`Id`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='佣金提现申请';

CREATE TABLE `Referrals` (
  `Id` int NOT NULL AUTO_INCREMENT,
  `Code` varchar(20) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci NOT NULL,
  `InviterUserId` int NOT NULL,
  `InviteePhoneOrEmail` varchar(20) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
  `InviteeUserId` int DEFAULT NULL,
  `Plan` varchar(20) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
  `BonusDays` int NOT NULL,
  `CreatedAt` datetime(6) NOT NULL,
  `Applied` tinyint(1) NOT NULL,
  `InviterId` int DEFAULT NULL,
  PRIMARY KEY (`Id`),
  UNIQUE KEY `IX_Referrals_Code` (`Code`),
  KEY `IX_Referrals_InviterId` (`InviterId`),
  CONSTRAINT `FK_Referrals_Users_InviterId` FOREIGN KEY (`InviterId`) REFERENCES `Users` (`Id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

CREATE TABLE `Users` (
  `Id` int NOT NULL AUTO_INCREMENT,
  `PhoneOrEmail` varchar(20) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci NOT NULL,
  `PasswordHash` varchar(64) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
  `WechatName` varchar(100) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
  `Scenario` varchar(20) CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci DEFAULT NULL,
  `CreatedAt` datetime(6) NOT NULL,
  `ReferralCode` varchar(8) DEFAULT NULL,
  `ReferrerId` int DEFAULT NULL,
  `ReferralCount` int NOT NULL DEFAULT '0',
  `RefBonusDays` int NOT NULL DEFAULT '0',
  PRIMARY KEY (`Id`),
  UNIQUE KEY `IX_Users_PhoneOrEmail` (`PhoneOrEmail`),
  UNIQUE KEY `ReferralCode` (`ReferralCode`)
) ENGINE=InnoDB AUTO_INCREMENT=21 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;

SET FOREIGN_KEY_CHECKS = 1;
