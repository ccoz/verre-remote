app-title = Verre Remote
app-title-host = Verre Remote · { $host }

# 通用操作
action-close = 关闭
action-cancel = 取消
action-save = 保存
action-done = 完成
action-copy = 复制
action-clear = 清除
action-refresh = 刷新
action-remove = 移除
action-add = 添加
action-open = 打开
action-browse = 浏览
action-up = 上一级
action-connect = 连接
action-reconnect = 重连
action-settings = 设置

# 状态
status-idle = 空闲
status-running = 运行中
status-awaiting-input = 等待处理
status-error = 出错
status-live = 在线
status-archived = 已归档
status-streaming = 输出中…

# 侧边栏
sidebar-no-host = 未连接主机
sidebar-new-chat = 新建对话
sidebar-search = 搜索
sidebar-search-placeholder = 搜索会话…
sidebar-projects = 项目
sidebar-no-projects = 还没有项目。新建一个会话即可添加。
sidebar-quick-chats = 快速对话
sidebar-all-projects = 全部项目
sidebar-search-results = 搜索结果（{ $count }）
sidebar-no-matches = 没有匹配的会话
sidebar-empty-no-host = 配对一台远程 Verre 主机以查看会话。
sidebar-empty-threads = 当前暂无会话。
sidebar-pinned = 已置顶
sidebar-recent = 最近会话
sidebar-hide-archived = 隐藏归档（{ $count }）
sidebar-show-archived = 显示归档（{ $count }）
sidebar-untitled = 未命名对话
sidebar-collapse-tooltip = 收起侧边栏
sidebar-expand-tooltip = 展开侧边栏
sidebar-hosts-tooltip = 切换或配对远程主机
sidebar-usage-tooltip = Agent 额度与用量
sidebar-no-rate-limits = 当前连接的 Agent 暂无额度数据。
sidebar-tooltip-reconnect = 重新连接远程主机
sidebar-tooltip-refresh = 刷新会话与项目列表
sidebar-tooltip-settings = 设置

# 顶栏
header-new-conversation = 新建对话
header-manage-hosts = 管理主机
header-rename = 重命名
header-rename-tooltip = 重命名对话
header-pin = 置顶
header-unpin = 取消置顶
header-archive = 归档
header-restore = 恢复
header-release = 释放进程
header-clear-error = 清除错误提示
header-git = Git
header-files = 文件
header-raw = 原始日志
header-more-tooltip = 会话操作
header-minimize-tooltip = 最小化
header-maximize-tooltip = 最大化
header-restore-window-tooltip = 还原窗口
header-close-window-tooltip = 关闭窗口

# 欢迎页与空状态
welcome-title = 连接到远程 Verre 主机
welcome-desc = 通过 Tailscale Serve、自建 HTTPS 反向代理或私网局域网直接控制远程 Verre 编程 Agent —— 无需浏览器，也无需本地 Agent 运行时。
welcome-cta = 配对远程主机
empty-select-title = 选择一个会话
empty-select-desc = 从左侧选择一个历史会话，或在远程 Verre 主机上发起新的对话。
loading-conversation = 正在加载会话…

# 连接状态横幅
banner-reconnecting = 正在重连（第 { $attempt } 次）：{ $reason }
banner-auth-required = 需要重新认证：{ $message }
banner-repair = 重新配对
banner-index-memory = 远程主机历史索引当前运行在内存中：{ $error }

# 新建会话
new-thread-heading = 发起远程对话
new-thread-desc = 选择远程主机上的 Agent 与工作目录。你输入的内容会原样直达原生 Agent，不做任何注入。
new-thread-agent = Agent
new-thread-workspace = 工作目录
new-thread-no-projects = （远程主机暂无已知项目）
new-thread-rate-limit = { $label }：已使用 { $percent }%

# 时间线
timeline-load-earlier = 加载更早消息
timeline-loading-earlier = 正在加载更早消息…
timeline-load-earlier-failed = 加载更早消息失败：{ $error }
timeline-retry-earlier = 重试
timeline-jump-latest = 回到最新
timeline-empty-title = 暂无消息
timeline-empty-desc = 在下方输入内容以继续远程主机上的该会话。
timeline-copied-response = 已复制回复内容
timeline-copied-code = 已复制代码块
timeline-copied-link = 已复制链接到剪贴板
timeline-thinking = 思考中…
timeline-thinking-label = 思考
timeline-reasoning = 思考过程（{ $chars } 字）
timeline-steps-summary = 已执行 { $steps } 步
timeline-steps-running = 正在执行（{ $steps } 步）…
timeline-steps-failed = 失败 { $count } 次
timeline-steps-reads = 读取 { $count } 个文件
timeline-steps-edits = 修改 { $count } 个文件
timeline-steps-cmds = 运行 { $count } 条命令
timeline-delegated-to = 委派给 { $agent }
timeline-view-child = 查看 →
timeline-plan = 执行计划
timeline-child-sessions = 关联子会话：
timeline-action-needed = 需要确认
timeline-approved = 已批准（{ $id }）
timeline-answered = 已回答（{ $count } 项）
timeline-cancelled = 已取消
timeline-submit-answers = 提交回答
timeline-answer-placeholder = 输入你的回答…
timeline-diff-truncated = … 其余 { $count } 行在内联视图中已省略

# 输入框
composer-queued = 排队中（{ $count }）
composer-cancel-queued-tooltip = 取消排队消息
composer-delivery-unconfirmed = 发送状态未确认：{ $reason }
composer-check-status = 检查状态
composer-send-anyway = 仍然发送
composer-dismiss = 忽略
composer-readonly = 该会话为只读历史记录，当前 Agent 无法继续对话。
composer-unknown-command = /{ $name } 不在该 Agent 声明的命令列表中，将作为普通文本原样发送。
composer-mentions-for = 匹配 @{ $query }
composer-close-mentions-tooltip = 关闭补全
composer-placeholder-disconnected = 连接已断开，正在重连远程主机…
composer-placeholder-steer = 发送中途引导消息…
composer-placeholder-queue = 加入下一轮排队消息…
composer-placeholder-default = 给 { $agent } 发消息…
composer-placeholder-generic = 给远程 Agent 发消息…
composer-load-options = 加载选项
composer-add-tooltip = 选择要上传的文件
composer-pick-files-title = 选择要附加的图片
composer-filter-images = 图片文件
composer-images-only = 远程会话仅支持上传图片文件（PNG、JPEG、GIF、WebP）；如需引用远程主机上的代码文件，请输入 @。
composer-file-dialog-unavailable = 当前桌面环境无法打开系统文件选择框。
composer-attach-failed = 读取文件失败：{ $error }
composer-attached-files = 已附加 { $count } 张图片
composer-mention-file = 引用文件
composer-slash-command = 斜杠命令
composer-more-options = 更多选项
composer-reset-default = 恢复默认
composer-no-images = { $agent } 不支持图片输入
composer-paste-image = 粘贴图片
composer-paste-image-tooltip = 从剪贴板附加图片
composer-attached-image = 已附加剪贴板图片
composer-image-too-large = 剪贴板图片超过 8 MiB 限制
composer-no-clipboard-image = 剪贴板中没有图片
composer-stop = 停止
composer-send = 发送
composer-steer = 引导
composer-queue = 排队

# 主机管理与配对弹窗
hosts-dialog-title = 远程 Verre 主机
hosts-paired = 已配对主机
hosts-active = 当前连接
hosts-admin = 主机管理权限
hosts-remove-tooltip = 移除已保存主机
hosts-pair-new = 配对新主机
hosts-pair-hint = 粘贴远程 Verre「设置 → 远程访问」生成的 #pair= 配对链接，或手动输入主机地址（Tailscale Serve HTTPS / 反向代理 / 局域网 HTTP）与一次性配对码。
hosts-address-label = 主机地址或配对链接
hosts-address-placeholder = https://machine.tailnet.ts.net:8443 或 http://192.168.1.10:47600/#pair=...
hosts-code-label = 配对码
hosts-code-placeholder = 一次性配对码
hosts-device-label = 设备名称
hosts-device-placeholder = 我的笔记本
hosts-retry-tip = 提示：若超时但主机已消耗配对码，直接再次点击配对会自动复用同一会话提案以安全恢复。
hosts-pairing = 配对中…
hosts-pair-connect = 配对并连接
hosts-paired-toast = 已成功配对远程 Verre 主机

# 右侧检查抽屉
drawer-tab-git = Git 变更
drawer-tab-file = 文件预览
drawer-tab-raw = 原始日志
drawer-close-tooltip = 关闭侧栏
drawer-no-workspace = 无工作区
drawer-no-workspace-git = 打开关联项目目录的会话即可查看 Git 状态与 Diff。
drawer-no-workspace-file = 打开关联工作区的会话即可预览项目文件。
drawer-refresh-git-tooltip = 刷新 Git 状态
drawer-loading-git = 正在加载 { $cwd } 的 Git 状态…
drawer-not-git = 当前目录不是 Git 仓库。
drawer-git-clean = 工作区很干净，暂无未提交改动。
drawer-preview-file = 预览文件
drawer-binary-diff = 二进制文件，无法预览文本差异。
drawer-no-diff = 未返回差异内容。
drawer-diff-truncated = 差异内容超出主机大小限制，已截断。
drawer-file-placeholder = 相对文件路径（例如 Cargo.toml）
drawer-file-empty = 在上方输入相对路径，或在对话时间线中点击文件引用。
drawer-truncated = 已截断
drawer-copied-file = 已复制文件内容
drawer-image-decode-failed = 无法解码图片（{ $mime }）。
drawer-pdf-hint = PDF 文件由远程主机直接流式传输下载。
drawer-download-pdf = 下载 PDF
drawer-is-dir = 该路径是远程主机上的目录。
drawer-no-thread = 未打开会话
drawer-no-thread-raw = 打开任意会话即可审查与原生 Agent 的原始通信日志。
drawer-raw-filter = 过滤原始日志…
drawer-raw-all = 全部
drawer-raw-entries = { $count } 条
drawer-raw-copy-all = 全部复制
drawer-raw-copied-all = 已复制原始日志
drawer-raw-copied-entry = 已复制该条日志
drawer-git-files-count = { $count } 个变更
drawer-copy-path-tooltip = 复制路径
drawer-mention-file-tooltip = 在输入框中引用
drawer-preview-file-tooltip = 预览文件
drawer-copied-path = 已复制路径
drawer-refresh-raw-tooltip = 刷新原始日志
drawer-loading-raw = 正在加载原始通信日志…
drawer-raw-empty = 该会话暂无原始日志（尚未在 Verre 中附加运行过）。

# 设置弹窗
settings-title = 设置
settings-appearance = 外观主题
settings-theme-system = 跟随系统
settings-theme-light = 浅色
settings-theme-dark = 深色
settings-language = 界面语言
settings-lang-system = 跟随系统
settings-notifications-section = 通知与窗口
settings-notifications-toggle = 桌面通知（审批请求、任务完成、运行失败）
settings-tray-toggle = 关闭窗口时驻留系统托盘
settings-connected-host = 当前连接的远程主机
settings-host-meta-admin = Verre { $version } · { $hostname }（{ $platform }）· 已授权主机管理
settings-host-meta-standard = Verre { $version } · { $hostname }（{ $platform }）· 标准配对设备
settings-revoke-self = 在远程主机上撤销本设备
settings-host-projects = 远程主机项目
settings-project-path-placeholder = 远程主机上的绝对目录路径
settings-add-this-folder = 添加当前目录
settings-manage-host-hint = 添加远程主机目录需要使用 HTTPS 主机管理配对码；手动添加且无会话的空项目仍可直接移除。

# 托盘与系统通知
tray-open = 打开 Verre Remote
tray-quit = 退出
notify-approval-title = 需要审批确认
notify-completed-title = 对话已完成
notify-failed-title = 会话执行失败

# 历史消息编辑、逐轮分叉与文件检查点恢复（Verre v0.7.5 / v0.7.6）
item-fork-from-here = 从这里分叉
thread-fork = 分叉会话
thread-detach-background-title = 仍有后台任务正在运行
thread-detach-background-body = 释放进程可能会中断当前后台任务，是否继续释放并编辑？
history-rollback = 从这里编辑
history-rewind-files = 恢复文件至此检查点
history-rollback-title = 从这条消息编辑？
history-rollback-body = 移除这一轮及之后的对话，文件改动不撤销。
history-rollback-confirm = 编辑
history-release-and-edit = 释放进程并编辑
history-edit-in-branch = 分支编辑
history-edit-in-branch-title = 在新分支编辑？
history-edit-in-branch-body = 从此消息前新建分支，原对话与文件改动保留。
history-edit-in-branch-confirm = 分支编辑
history-edit-in-new-chat = 在新对话编辑
history-edit-in-new-chat-title = 在新对话编辑？
history-edit-in-new-chat-body = 将此消息带入新对话，原对话保留。
history-edit-in-new-chat-confirm = 新建对话
history-images-not-restored = 部分图片无法恢复，请重新添加。
history-rewind-title = 恢复文件？
history-rewind-body = 受跟踪的文件会恢复到此消息之前的状态，对话内容保留。
history-checking = 正在检查检查点…
history-rewind-unavailable = 此消息没有可用的文件检查点。
history-rewind-no-files = 没有文件会改变。
history-rewind-file-list = 将恢复的文件（{ $count }）
history-rewound-skipped = 有些文件的路径上有链接，恢复不安全，已保持原样（{ $count } 个）。
history-rewind-confirm = 恢复文件
history-rewound = 文件已恢复
timeline-copied-message = 已复制消息

# 旁问（/btw）
drawer-tab-side = 旁问
side-title = 旁问
side-placeholder = 提问，不加入对话…
side-ask = 提问
side-clear = 清空
side-empty = 回答会用到这个对话的上下文，但不会写进对话。
side-command = 旁问一句，不打断当前任务
side-text-only = 旁问只支持文字。
side-unsupported = 当前会话或 Agent 不支持旁问。

# 输入框上下文占用与斜杠指令补全
composer-context-short = 上下文
composer-context-used = 上下文：已用 { $n }%
composer-context-tokens = { $used } / { $window } tokens
composer-commands-header = 斜杠指令

# 会话内查找与运行提示
find-placeholder = 在会话中查找
find-previous = 上一个匹配
find-next = 下一个匹配
find-close = 关闭查找
find-no-results = 无结果
timeline-working = 正在处理…

# 会话菜单完善、Markdown 导出与永久删除
thread-open-parent = 打开父会话
thread-copy-resume = 复制续接命令
thread-copied-resume = 已复制续接命令
thread-copy-markdown = 复制为 Markdown
thread-copied-markdown = 已复制为 Markdown
thread-export-markdown = 导出为 Markdown
thread-exported-markdown = 已导出至 { $path }
thread-export-failed = 导出 Markdown 失败：{ $error }
thread-copy-id = 复制会话 ID
thread-copied-id = 已复制会话 ID
thread-delete = 删除对话…
thread-delete-unsupported = { $agent } 没有删除单个对话的功能
thread-delete-title = 永久删除这个对话？
thread-delete-body = { $agent } 会从它自己的记录里删除这个对话，{ $agent } 里也看不到了。Verre 同时清掉它的搜索记录、草稿、名字和诊断记录。项目里的文件不受影响。
thread-delete-children = 还会永久删除 { $count } 个关联的后台子会话，并清除它们的草稿。
thread-delete-confirm = 删除
thread-deleted = 已删除对话
sidebar-pin-project = 置顶项目
sidebar-unpin-project = 取消置顶项目
sidebar-archive-all-project = 归档此项目全部会话
sidebar-add-project = 添加项目
action-retry = 重试
action-loading = 加载中…

# Verre v0.7.7–v0.7.9 同步与新建项目 / 文件夹浏览器
item-subagent = 子代理
item-raw-tool = 原始数据（{ $name }）
new-thread-title = 新建会话
composer-quick-chat = 快速对话
composer-project-search = 项目…
composer-no-projects = 未找到匹配的项目
composer-add-folder = 添加文件夹…
composer-no-agents = 未检测到可用 Agent
composer-needs-sign-in = 需要登录
composer-refresh-agents = 刷新 Agent
remote-add-folder-local = 需要主机管理权限配对码才能添加远程主机目录
folder-title = 选择文件夹
folder-choose = 选择此文件夹
folder-up = 上一级
folder-drives = 输入远程主机路径或驱动器
folder-empty = 空文件夹
folder-path = 路径
project-added-toast = 已添加项目 { $name }
project-add-failed = 添加项目失败：{ $error }
item-turn-tokens = { $input } 输入 · { $output } 输出
thread-forked = 已分叉新会话

# Verre v0.7.11–v0.8.6+ 同步适配
timeline-timed-out = 已超时
timeline-auto-deny-in = { $time } 后自动拒绝
timeline-open-question = 待回答问题
timeline-loading-tool-output = 正在加载输出…
item-turn-started = 开始于 { $time }
item-turn-thinking = 思考耗时 { $duration }
composer-leaves-thread = /{ $name } 会切换至其他会话，当前会话不支持执行此命令。
composer-queue-held = 将在下次发送时发出（{ $count }）
composer-cancel-send = 取消发送
side-separate = 每次旁问都会独立执行，不会保留此前旁问的上下文。
thread-mark-unread = 标为未读
thread-mark-read = 标为已读
thread-resume-session = 恢复会话
thread-resuming-session = 正在恢复会话…
thread-session-resumed = 已在远程主机恢复会话
composer-context-tokens-only = 上下文已用 { $used } tokens
usage-limits-title = 用量额度
usage-remaining = 剩余 { $n }%
usage-used = 已用 { $n }%
usage-resets-in = { $time } 后重置
usage-reset-done = 已重置
usage-updated-now = 刚刚更新
usage-updated-ago = { $time } 前更新
usage-routed-via = 通过 { $provider }
usage-current-model = 当前模型
