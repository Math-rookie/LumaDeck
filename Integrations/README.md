# 本地事件接入

推荐在「设置 → AI 消息提醒」里管理接入。检测只读，用户选择接入或解除后才会改动对应客户端。每次变更使用独立的本地备份目录，原本不存在的配置用 .absent 标记。遇到同名冲突、损坏的 JSON 或无法验证的客户端会跳过，不会代替用户批准权限或信任回调。Windows 原生通知保持不变。

在 LumaDeck.data/ai-reminders.json 中，disabled 表示暂停的来源，disconnected 表示解除的来源，两者都会停止该来源的专属提醒。重新接入时保留独立开关的状态。测试只向当前安装的 Dock 发出固定来源和状态，使用独立的测试标记，不会激活客户端。

安装包随附 DeepSeek Harness 离线插件。以下是手动配置示例，使用前请备份。请在 Windows 下把示例中的 `LumaDeck.exe` 替换为可信安装目录中的可执行文件绝对路径。JSON 路径中的反斜杠需写两次。保留其他回调和权限策略。

## Codex

仅合并下面的 [PermissionRequest 回调](https://learn.chatgpt.com/docs/hooks) 到用户目录下 `.codex/hooks.json` 的 hooks 对象。使用自定义 CODEX_HOME 时以该目录为准。在 Codex 的 `/hooks` 中核对路径后手动信任。完成和失败由本机只读索引提供，索引格式变化或不可用时会跳过。无须启用日志或配置 notify。

```json
{"hooks":{"PermissionRequest":[{"hooks":[{"type":"command","command":"LumaDeck.exe --ai-hook codex approval","timeout":3}]}]}}
```

## Antigravity

把 [命名回调](https://antigravity.google/docs/hooks/) 合并到用户目录下的 `.gemini/config/hooks.json`。只在 Stop 时流式解析状态和主任务判断字段。未使用的输入字段直接跳过，不打开传入的任何路径。没有工具执行、权限批准或权限拒绝操作。

```json
{
  "LumaDeck": {
    "PreToolUse": [{"matcher":"^ask_question$","hooks":[{"type":"command","command":"LumaDeck.exe --ai-hook antigravity approval","timeout":3}]}],
    "PostToolUse": [{"matcher":"^ask_question$","hooks":[{"type":"command","command":"LumaDeck.exe --ai-hook antigravity clear","timeout":3}]}],
    "Stop": [{"type":"command","command":"LumaDeck.exe --ai-hook antigravity stop","timeout":3}]
  }
}
```

移除时只删除名为 LumaDeck 的定义和 Codex 指向本安装目录的单条回调。请在卸载 LumaDeck 前断开这些集成。

## DeepSeek Harness

按[桌面端说明](https://github.com/deepseek-ai/deepseek-harness/blob/master/apps/desktop/README.md)先完全退出，再使用对应版本的 dsh 命令。安装目录中的 Integrations/DeepSeekHarness 只含本地插件所需的清单、补丁与代码。重新打开客户端生效。

```powershell
dsh plugin --profile desktop add "$env:LOCALAPPDATA\Programs\LumaDeck\Integrations\DeepSeekHarness" --offline --ignore-scripts
```

需要移除时在完全退出桌面端后运行 `dsh plugin --profile desktop remove dsh-plugin-lumadeck --config.offline=true --config.ignore-scripts=true`。合成测试可运行 `node --test Integrations/DeepSeekHarness/index.test.js`。

## Gemini 和本地测试

Gemini Windows 无需安装回调。仅在唯一匹配的桌面主窗口中查询固定按钮条件的命中个数，无法稳定识别时不发出推断。是否能识别失败取决于是否出现受支持的任务重试按钮。

本地程序可以向同一目录的运行实例投递固定枚举，例如 `LumaDeck.exe --ai-event gemini completed`。来源仅有 codex、antigravity、deepseek 和 gemini。状态仅有 completed、approval、failed 和 clear。此接口用于显示，不能证明事件的来源，也不能自动确认任何请求。最终状态会替换同一来源的旧状态。切勿把命令、任务内容或凭据作为参数。
