# freenotes — 个人笔记 Windows 版

## 使用
1. 双击 exe(无命令行窗口)→ 原生窗口打开
2. 顶栏三按钮: ＋ 新建(右侧清空写新笔记)/ 💾 保存(保存当前笔记)/ ⚙ 设置(令牌+上传/下载同步)
3. 左侧边栏列出笔记目录(双击打开),☰ 按钮可折叠/展开边栏
4. 同步: 设置窗里 ⬆ 上传同步(本地→云端)与 ⬇ 下载同步(云端→本地, 含知识库镜像)分开执行
5. 数据目录: ~/FreeNotes/notes(笔记)+ ~/FreeNotes/kb(知识库镜像), 与手机 APK / Agent 库三端同仓联通(Gitee muxinyide/personal-notes)

## 构建
cargo build --release(需 gnu 工具链+ mingw64 gcc, PATH 含 C:/mingw64/bin)

## CLI
freenotes.exe --sync push / --sync pull / --sync — 无界面同步(GUI 子系统下日志落 ~/.freenotes/last_sync.log)
