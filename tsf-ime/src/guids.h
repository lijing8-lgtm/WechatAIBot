#pragma once

#include <msctf.h>
#include <windows.h>

// ============================================================================
// WechatAIBot TSF 输入法 - 专属 GUID
//
// 来源: 基于 OpenLess (https://github.com/Open-Less/openless) windows-ime 改编
//       原项目 MIT 授权, 允许商用/修改/闭源 (保留声明即可, 见 LICENSE-OPENLESS.txt)
//       微泡(WePulse)的 WePulseTextService 同样改编自此项目
//
// 重要: GUID 已重新生成, 避免与 OpenLess / WePulse 的 COM 组件冲突
//       (若复用原 GUID, 两个输入法同时注册会导致 CLSID 撞车)
//
// 生成时间: 2026-08-31
// ============================================================================

// COM 类 ID (Text Service 本体)
inline constexpr CLSID CLSID_WechatAIBotTextService = {
    0xa5a433da,
    0xfade,
    0x416a,
    {0xa1, 0x7f, 0x9c, 0x0e, 0x57, 0x97, 0x5f, 0x14},
};

// 输入法语言 Profile GUID (注册到 TSF 用)
inline constexpr GUID GUID_WechatAIBotProfile = {
    0xe7cbeb67,
    0xc058,
    0x48ca,
    {0xb5, 0xd9, 0xf1, 0x30, 0x37, 0xb8, 0xe1, 0x94},
};

// 输入法显示名 (系统输入法列表里看到的名称)
inline constexpr wchar_t kWechatAIBotImeName[] = L"微客 AI 输入";

// 语言 ID: 0x0804 = 简体中文 (必须与目标输入语言匹配, 否则微信等中文应用不加载)
inline constexpr LANGID kWechatAIBotLangId = 0x0804;
