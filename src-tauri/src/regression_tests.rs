//! v5.6.1 P0-2 (老板目标模式 9/7): 一键回归 mock 链路。
//!
//! 覆盖"回复大脑"全链路: 白名单 → KB → RAG → LLM (测试环境无凭证本地快速失败
//! → mock 兜底) → 回复产出。铁律保证:
//!   - 不碰真实微信 (不发一条消息, 不点一次鼠标)
//!   - 不碰真实云端 (测试进程 data 目录在 target/*/deps 下, 无 config.json,
//!     ensure_token 本地失败, 零网络请求)
//!   - cargo test 全绿是发布闸门 (scripts/run-tests.ps1)
//!
//! 运行方式: powershell -File scripts\run-tests.ps1

#[cfg(test)]
mod regression_mock {
    use crate::history_store::HistoryStore;
    use crate::reply_pipeline::ReplyPipeline;
    use crate::reply_pipeline::AutoReplyEntry;

    fn make_pipeline(whitelist_name: &str) -> ReplyPipeline {
        let db = std::env::temp_dir().join(format!(
            "weike_regress_{}_{}.db",
            std::process::id(),
            whitelist_name
        ));
        let _ = std::fs::remove_file(&db);
        let h = HistoryStore::new(db).expect("history store 构造失败");
        let list = vec![AutoReplyEntry {
            name: whitelist_name.to_string(),
            persona: String::new(),
        }];
        ReplyPipeline::new(h, list)
    }

    #[test]
    fn e2e_whitelist_message_produces_reply() {
        // 核心铁律「每条必回」管道级验证: 名单内消息必须产出回复
        // (测试环境无 JWT/无网络 → LLM 走 mock 兜底, action 仍必须是 reply)
        let mut p = make_pipeline("李女士");
        let r = p.process("李女士", "你好,发货到上海要几天?", None);
        assert_eq!(
            r.action, "reply",
            "白名单内消息必须回复 (每条必回铁律), reason={}",
            r.reason
        );
        let reply = r.reply.expect("action=reply 必须带回复文本");
        assert!(!reply.trim().is_empty(), "回复文本不能为空");
    }

    #[test]
    fn e2e_off_whitelist_message_is_skipped() {
        // 名单外不回复 (白名单闸)
        let mut p = make_pipeline("李女士");
        let r = p.process("路人甲", "你好", None);
        assert_eq!(r.action, "skip", "名单外消息必须 skip, reason={}", r.reason);
    }

    #[test]
    fn e2e_empty_text_is_skipped_no_reply_loop() {
        // A4 守卫 (老板 9/2): 空文本 (OCR 只剩时间戳) 不回防连发
        let mut p = make_pipeline("李女士");
        let r = p.process("李女士", "   ", None);
        assert_eq!(r.action, "skip", "空文本必须 skip 防连发, reason={}", r.reason);
    }

    #[test]
    fn e2e_pipeline_always_decides_never_hangs() {
        // 任意输入必须给出确定 action (reply/skip/block), 不允许 panic / 空动作
        let mut p = make_pipeline("李女士");
        for msg in ["在吗", "价格多少", "  ", "！！！？？？？"] {
            let r = p.process("李女士", msg, None);
            assert!(
                ["reply", "skip", "block"].contains(&r.action.as_str()),
                "消息 '{}' 必须产出确定 action, 实际 '{}' reason={}",
                msg,
                r.action,
                r.reason
            );
        }
    }
}
