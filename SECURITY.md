# 安全策略 / Security Policy

## 本地优先设计
- Loopforge 核心功能（音频导入、捕获、分轨、MIDI 转写、调性检测）完全在本机执行，无账号系统、无遥测上报、无云端音频上传。
- 仅在用户主动点击“下载”且关闭“离线模式”时发起 HTTPS 请求；所有模型文件下载或本地导入后都会校验 SHA-256 摘要，校验失败的文件会被拒绝，不会进入可执行路径。

## 报告漏洞
如发现安全问题或依赖风险，请通过 GitHub Security Advisories 或私密联系仓库维护者报告，勿在公开 Issue 中粘贴敏感本地路径、凭据或可执行 PoC。

Please report security issues privately through GitHub Security Advisories rather than posting sensitive details publicly.
