# freenotes — 个人笔记 Windows 版
Rust 实现, 与手机 APK(PersonalNotes)/Agent 知识库(context-hub)三端联通。Gitee 仓 muxinyide/personal-notes 同步引擎 v3(FNV+sha 状态机), 本地服务+浏览器渲染(RDP 安全)。构建: cargo build --release。使用: 首启在设置页填 Gitee 令牌(与 APK 同仓同令牌), 同步按钮双向同步 notes/, 知识库页浏览 kb/ 镜像。--sync 参数可无界面同步(自动化)。
