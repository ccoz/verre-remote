app-title = Verre Remote
app-title-host = Verre Remote · { $host }

# Common actions
action-close = Close
action-cancel = Cancel
action-save = Save
action-done = Done
action-copy = Copy
action-clear = Clear
action-refresh = Refresh
action-remove = Remove
action-add = Add
action-open = Open
action-browse = Browse
action-up = Up
action-connect = Connect
action-reconnect = Reconnect
action-settings = Settings

# Status
status-idle = Idle
status-running = Running
status-awaiting-input = Needs input
status-error = Error
status-live = Live
status-archived = Archived
status-streaming = Streaming…

# Sidebar
sidebar-no-host = No host
sidebar-new-chat = New chat
sidebar-search = Search
sidebar-search-placeholder = Search threads…
sidebar-projects = Projects
sidebar-no-projects = No projects yet. Start a conversation to add one.
sidebar-quick-chats = Quick chats
sidebar-all-projects = All projects
sidebar-search-results = Search results ({ $count })
sidebar-no-matches = No matching threads
sidebar-empty-no-host = Pair a remote Verre host to view conversations.
sidebar-empty-threads = No conversations here yet.
sidebar-pinned = Pinned
sidebar-recent = Recent
sidebar-hide-archived = Hide archived ({ $count })
sidebar-show-archived = Show archived ({ $count })
sidebar-untitled = Untitled conversation
sidebar-collapse-tooltip = Collapse sidebar
sidebar-expand-tooltip = Expand sidebar
sidebar-hosts-tooltip = Switch or pair remote hosts
sidebar-usage-tooltip = Agent rate limits
sidebar-no-rate-limits = No rate limits reported by connected agents yet.
sidebar-tooltip-reconnect = Reconnect to remote host
sidebar-tooltip-refresh = Refresh threads and projects
sidebar-tooltip-settings = Settings

# Header
header-new-conversation = New conversation
header-manage-hosts = Manage hosts
header-rename = Rename
header-rename-tooltip = Rename conversation
header-pin = Pin
header-unpin = Unpin
header-archive = Archive
header-restore = Restore
header-release = Release
header-clear-error = Clear error
header-git = Git
header-files = Files
header-raw = Raw
header-more-tooltip = Conversation actions
header-minimize-tooltip = Minimize
header-maximize-tooltip = Maximize
header-restore-window-tooltip = Restore
header-close-window-tooltip = Close

# Welcome & empty states
welcome-title = Connect to a remote Verre host
welcome-desc = Control your remote Verre coding agents directly over Tailscale Serve, HTTPS reverse proxy, or private LAN — no browser or local agent runtime required.
welcome-cta = Pair a remote host
empty-select-title = Select a conversation
empty-select-desc = Pick a thread from the sidebar or start a new conversation on your remote Verre host.
loading-conversation = Loading conversation…

# Connection banners
banner-reconnecting = Reconnecting (attempt { $attempt }): { $reason }
banner-auth-required = Authentication required: { $message }
banner-repair = Re-pair
banner-index-memory = Host history index running in memory: { $error }

# New thread
new-thread-heading = Start a remote conversation
new-thread-desc = Choose the agent and workspace on your remote host. What you type goes directly to the native agent unchanged.
new-thread-agent = Agent
new-thread-workspace = Workspace folder
new-thread-no-projects = (No known projects on host)
new-thread-rate-limit = { $label }: { $percent }% used

# Timeline
timeline-load-earlier = Load earlier messages
timeline-loading-earlier = Loading earlier messages…
timeline-load-earlier-failed = Could not load earlier messages: { $error }
timeline-retry-earlier = Retry
timeline-jump-latest = Jump to latest
timeline-empty-title = No messages yet
timeline-empty-desc = Send a prompt below to continue this session on the remote host.
timeline-copied-response = Copied response
timeline-copied-code = Copied code block
timeline-copied-link = Copied link to clipboard
timeline-thinking = Thinking…
timeline-thinking-label = Thinking
timeline-reasoning = Reasoning ({ $chars } chars)
timeline-steps-summary = Executed { $steps } step(s)
timeline-steps-running = Working ({ $steps } step(s))…
timeline-steps-failed = { $count } failed
timeline-steps-reads = Read { $count } file(s)
timeline-steps-edits = Edited { $count } file(s)
timeline-steps-cmds = Ran { $count } command(s)
timeline-delegated-to = Delegated to { $agent }
timeline-view-child = View →
timeline-plan = Plan
timeline-child-sessions = Child sessions:
timeline-action-needed = Action needed
timeline-approved = Approved ({ $id })
timeline-answered = Answered ({ $count } item(s))
timeline-cancelled = Cancelled
timeline-submit-answers = Submit answers
timeline-answer-placeholder = Type your answer…
timeline-diff-truncated = … { $count } more lines truncated in inline view

# Composer
composer-queued = Queued ({ $count })
composer-cancel-queued-tooltip = Cancel queued message
composer-delivery-unconfirmed = Delivery unconfirmed: { $reason }
composer-check-status = Check status
composer-send-anyway = Send anyway
composer-dismiss = Dismiss
composer-readonly = This conversation is read-only history and cannot be resumed by this agent.
composer-unknown-command = /{ $name } is not advertised by this agent and will be sent verbatim as plain text.
composer-mentions-for = Mentions for @{ $query }
composer-close-mentions-tooltip = Close mentions
composer-placeholder-disconnected = Disconnected — reconnecting to remote host…
composer-placeholder-steer = Send a mid-turn steering message…
composer-placeholder-queue = Queue next message…
composer-placeholder-default = Message { $agent }…
composer-placeholder-generic = Message the remote agent…
composer-load-options = Load options
composer-add-tooltip = Choose files to attach
composer-pick-files-title = Choose images to attach
composer-filter-images = Images
composer-images-only = Only image files (PNG, JPEG, GIF, WebP) can be uploaded to a remote host. Use @ to reference files on the remote workspace.
composer-file-dialog-unavailable = System file dialog is unavailable on this desktop environment.
composer-attach-failed = Could not read file: { $error }
composer-attached-files = Attached { $count } image(s)
composer-mention-file = Mention file
composer-slash-command = Slash command
composer-more-options = More options
composer-reset-default = Reset to default
composer-no-images = { $agent } does not accept image input
composer-paste-image = Paste image
composer-paste-image-tooltip = Attach image from clipboard
composer-attached-image = Attached clipboard image
composer-image-too-large = Clipboard image exceeds 8 MiB limit
composer-no-clipboard-image = No image in clipboard
composer-stop = Stop
composer-send = Send
composer-steer = Steer
composer-queue = Queue

# Hosts & pairing dialog
hosts-dialog-title = Remote Verre Hosts
hosts-paired = Paired hosts
hosts-active = Active
hosts-admin = Host admin
hosts-remove-tooltip = Remove saved host
hosts-pair-new = Pair a new host
hosts-pair-hint = Paste a #pair= link from Verre Settings → Remote access, or enter the host URL (Tailscale Serve HTTPS, reverse proxy, or LAN HTTP) and one-time pairing code.
hosts-address-label = Host address or pairing link
hosts-address-placeholder = https://machine.tailnet.ts.net:8443 or http://192.168.1.10:47600/#pair=...
hosts-code-label = Pairing code
hosts-code-placeholder = One-time code
hosts-device-label = Device name
hosts-device-placeholder = My Laptop
hosts-retry-tip = Tip: clicking Pair again reuses the same session proposal to recover safely if the host timed out after consuming the code.
hosts-pairing = Pairing…
hosts-pair-connect = Pair & Connect
hosts-paired-toast = Paired with remote Verre host

# Inspector drawer
drawer-tab-git = Git
drawer-tab-file = File
drawer-tab-raw = Raw log
drawer-close-tooltip = Close inspector
drawer-no-workspace = No workspace
drawer-no-workspace-git = Open a thread with a project directory to inspect Git status and diffs.
drawer-no-workspace-file = Open a thread with a workspace folder to preview project files.
drawer-refresh-git-tooltip = Refresh Git status
drawer-loading-git = Loading Git status for { $cwd }…
drawer-not-git = This directory is not a Git repository.
drawer-git-clean = Working tree is clean.
drawer-preview-file = Preview file
drawer-binary-diff = Binary file — diff preview unavailable.
drawer-no-diff = No diff content returned.
drawer-diff-truncated = Diff was truncated by the host size limit.
drawer-file-placeholder = Relative file path (e.g. Cargo.toml)
drawer-file-empty = Enter a relative path above or click a file reference in the timeline.
drawer-truncated = Truncated
drawer-copied-file = Copied file content
drawer-image-decode-failed = Image ({ $mime }) could not be decoded.
drawer-pdf-hint = PDF preview is streamed directly from the remote host.
drawer-download-pdf = Download PDF
drawer-is-dir = This path is a directory on the remote host.
drawer-no-thread = No open thread
drawer-no-thread-raw = Open a thread to inspect its exact wire traffic with the native agent.
drawer-raw-filter = Filter wire log…
drawer-raw-all = All
drawer-raw-entries = { $count } entries
drawer-raw-copy-all = Copy all
drawer-raw-copied-all = Copied wire log
drawer-raw-copied-entry = Copied entry
drawer-git-files-count = { $count } changed
drawer-copy-path-tooltip = Copy file path
drawer-mention-file-tooltip = Mention in composer
drawer-preview-file-tooltip = Preview file
drawer-copied-path = Copied path
drawer-refresh-raw-tooltip = Refresh raw wire log
drawer-loading-raw = Loading raw wire log…
drawer-raw-empty = No wire log recorded for this session (not yet attached in Verre).

# Settings dialog
settings-title = Settings
settings-appearance = Appearance
settings-theme-system = System
settings-theme-light = Light
settings-theme-dark = Dark
settings-language = Language
settings-lang-system = Follow system
settings-notifications-section = Notifications & Window
settings-notifications-toggle = Desktop notifications (approvals, completed, failed)
settings-tray-toggle = Keep running in system tray when window closes
settings-connected-host = Connected Remote Host
settings-host-meta-admin = Verre { $version } · { $hostname } ({ $platform }) · Host management enabled
settings-host-meta-standard = Verre { $version } · { $hostname } ({ $platform }) · Standard paired device
settings-revoke-self = Revoke this device on host
settings-host-projects = Host Projects
settings-project-path-placeholder = Absolute folder path on remote host
settings-add-this-folder = Add this folder
settings-manage-host-hint = Adding host directories requires an HTTPS Host Management pairing code. Manually added empty projects can still be removed.

# Tray & notifications
tray-open = Open Verre Remote
tray-quit = Quit
notify-approval-title = Approval needed
notify-completed-title = Turn completed
notify-failed-title = Session failed

# History edit, per-turn fork & file rewind (Verre v0.7.5 / v0.7.6)
item-fork-from-here = Fork from here
thread-fork = Fork thread
thread-detach-background-title = Background work is still running
thread-detach-background-body = Releasing the session may interrupt active background tasks. Release and continue?
history-rollback = Edit from here
history-rewind-files = Rewind files to this point
history-rollback-title = Edit from this message?
history-rollback-body = Removes this message and later turns. File edits stay on disk.
history-rollback-confirm = Edit
history-release-and-edit = Release and edit
history-edit-in-branch = Edit in new branch
history-edit-in-branch-title = Edit in a new branch?
history-edit-in-branch-body = Starts a new branch before this message. Original chat and files stay as is.
history-edit-in-branch-confirm = Branch & edit
history-edit-in-new-chat = Edit in new chat
history-edit-in-new-chat-title = Edit in a new chat?
history-edit-in-new-chat-body = Opens a new chat with this message. Original chat stays as is.
history-edit-in-new-chat-confirm = New chat
history-images-not-restored = Some images could not be restored. Add them again.
history-rewind-title = Rewind files?
history-rewind-body = Tracked files return to how they were before this message. The conversation is kept.
history-checking = Checking checkpoint…
history-rewind-unavailable = No file checkpoint is available for this message.
history-rewind-no-files = No files would change.
history-rewind-file-list = Files to restore ({ $count })
history-rewound-skipped = Some files were left as they are because a link in their path made restoring them unsafe ({ $count }).
history-rewind-confirm = Rewind files
history-rewound = Files rewound
timeline-copied-message = Message copied

# Side questions (/btw)
drawer-tab-side = Side
side-title = Side question
side-placeholder = Ask without adding to the conversation…
side-ask = Ask
side-clear = Clear
side-empty = Answers use the context of this conversation and stay out of it.
side-command = Ask a side question without interrupting
side-text-only = Side questions accept text only.
side-unsupported = This agent does not support side questions on this session.

# Composer context meter & slash command picker
composer-context-short = Context
composer-context-used = Context: { $n }% used
composer-context-tokens = { $used } of { $window } tokens
composer-commands-header = Commands

# In-thread find & working state
find-placeholder = Find in thread
find-previous = Previous match
find-next = Next match
find-close = Close find
find-no-results = No results
timeline-working = Working…

# Thread menu parity, Markdown export & permanent deletion
thread-open-parent = Open parent session
thread-copy-resume = Copy resume command
thread-copied-resume = Copied resume command
thread-copy-markdown = Copy as Markdown
thread-copied-markdown = Copied conversation as Markdown
thread-export-markdown = Export as Markdown
thread-exported-markdown = Exported Markdown to { $path }
thread-export-failed = Could not export Markdown: { $error }
thread-copy-id = Copy session id
thread-copied-id = Copied session ID
thread-delete = Delete…
thread-delete-unsupported = { $agent } can't delete a single conversation
thread-delete-title = Delete this conversation for good?
thread-delete-body = { $agent } deletes it from its own records, so it is gone from { $agent } too. Verre also clears its search entry, draft, name and diagnostics. Files in the project stay as they are.
thread-delete-children = This also permanently deletes linked background sub-sessions ({ $count }) and clears their drafts.
thread-delete-confirm = Delete
thread-deleted = Conversation deleted
sidebar-pin-project = Pin project
sidebar-unpin-project = Unpin project
sidebar-archive-all-project = Archive all conversations
sidebar-add-project = Add project
action-retry = Retry
action-loading = Loading…

# Verre v0.7.7–v0.7.9 sync & New Project / Folder Browser
item-subagent = Subagent
item-raw-tool = Raw ({ $name })
new-thread-title = New thread
composer-quick-chat = Quick chat
composer-project-search = Project…
composer-no-projects = No matching projects
composer-add-folder = Add folder…
composer-no-agents = No agents found
composer-needs-sign-in = Sign in required
composer-refresh-agents = Refresh agents
remote-add-folder-local = Adding host folders requires a Host Management pairing code
folder-title = Select folder
folder-choose = Select folder
folder-up = Up
folder-drives = Host path or drives
folder-empty = Empty folder
folder-path = Path
project-added-toast = Added project { $name }
project-add-failed = Could not add project: { $error }
item-turn-tokens = { $input } in · { $output } out
thread-forked = Forked conversation

# Verre v0.7.11–v0.8.6+ sync
timeline-timed-out = Timed out
timeline-auto-deny-in = Auto-deny in { $time }
timeline-open-question = Open question
timeline-loading-tool-output = Loading output…
item-turn-started = Started { $time }
item-turn-thinking = Thought for { $duration }
composer-leaves-thread = /{ $name } switches sessions and is not supported inside this thread.
composer-queue-held = Will send next ({ $count })
composer-cancel-send = Cancel send
side-separate = Each side question starts separately and does not see earlier side answers.
thread-mark-unread = Mark unread
thread-mark-read = Mark read
thread-resume-session = Resume session
thread-resuming-session = Resuming session…
thread-session-resumed = Session resumed on remote host
composer-context-tokens-only = Context: { $used } tokens
usage-limits-title = Rate limits
usage-remaining = { $n }% left
usage-used = { $n }% used
usage-resets-in = Resets in { $time }
usage-reset-done = Reset
usage-updated-now = Updated just now
usage-updated-ago = Updated { $time } ago
usage-routed-via = via { $provider }
usage-current-model = Current
