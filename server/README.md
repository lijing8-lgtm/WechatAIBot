# 微客AI 云端服务 (server/)

生产部署于阿里云 ECS (Ubuntu), 由 systemd 管理: `wechatbot-ai` / `wechatbot-auth` / `wechatbot-payment`。

## 服务拓扑

| 服务 | 端口 | 职责 |
|---|---|---|
| wechatbot-ai | 6000 | AI 代理: 6 DashScope key 池 (AES 加密) + qwen3.7-flash + /api/embed 语义向量 + 按 user 月度配额 + rate limit |
| wechatbot-auth | 4460 | 手机号注册/登录 (JWT HS256) + 云片短信验证码 + 套餐状态 + IP/phone 注册风控 |
| wechatbot-payment | 4470 | 虎皮椒微信支付下单/回调 + 套餐激活 (Licenses 表) |
| nginx | 443 | dingdang.asia 反代 + TLS 终止 (/ai-proxy/ 90s 读超时) |

## 安全部署要点 (A38-A43)

1. **JWT_SECRET**: 仅从环境变量读取, `server.js` 无默认值 (缺失即 throw)。三个服务共用同一 secret。
2. **DashScope keys**: `.env` 只存 `DASHSCOPE_KEYS_CIPHER` (openssl aes-256-cbc+pbkdf2) 与 `DASHSCOPE_KEY_PASS`, 启动时解密, 解密失败拒绝启动。
3. **注册风控**: 同 IP 每小时 ≤5 次 send-sms; 同手机号 24h 仅一次注册。
4. **配额**: ai 服务按 user_id 月度计数 (quota.js, 文件持久化), 档位与客户端 limits.rs 对齐 (trial 500/std 2800/pro 12000/unl 日2000)。
5. **CORS 白名单**: dingdang.asia + tauri 本地 origin。

## .env

真实 `.env` 不入库 (含密钥)。模板见各服务目录 `.env.example`, 部署时填入真实值:

```bash
cp wechatbot-auth/.env.example wechatbot-auth/.env   # 然后填 JWT_SECRET 等
```

生成 JWT_SECRET: `openssl rand -hex 48`
加密 DashScope keys:
```bash
openssl rand -base64 32                    # → DASHSCOPE_KEY_PASS
echo -n "sk-key1,sk-key2" | openssl enc -aes-256-cbc -base64 -pbkdf2 -pass "pass:<KEY_PASS>" | tr -d '\n'   # → DASHSCOPE_KEYS_CIPHER (单行)
```

## 数据库

MySQL `weikeai_license` 库, 关键表 `Users (Id, PhoneOrEmail, PasswordHash)` / `Licenses (LicenseKey, UserId, Plan, ActivatedAt, ExpiresAt, Hwid, Revoked)` / `Orders`。
