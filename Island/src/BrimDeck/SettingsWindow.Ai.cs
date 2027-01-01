using System.Diagnostics;
using System.IO;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;

namespace BrimDeck;

public sealed partial class SettingsWindow
{
    private readonly AiReminders _reminders = new(AiPaths.ForApp(
        Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "..")),
        Environment.GetEnvironmentVariable("LUMADECK_IMMERSION_FIXTURE") == "1"));
    private AiReport? _aiReport;
    private bool _aiBusy;
    private string _testKind = "completed";

    private void SetAiBusy(bool busy)
    {
        if (_page != AiReminderPage || Searching) return;
        foreach (UIElement row in _content.Children) row.IsEnabled = !busy;
    }

    private async void AiWork(Func<AiReport> run)
    {
        if (_aiBusy) return;
        _aiBusy = true;
        SetAiBusy(true);
        try { _aiReport = await Task.Run(run); }
        catch { _aiReport = new([], "暂时无法完成操作，请刷新检测。"); }
        finally
        {
            _aiBusy = false;
            SetAiBusy(false);
            if (_page != AiReminderPage || _selectedPage != AiReminderPage || Searching) _aiReport = null;
            else if (IsLoaded) ShowPage(AiReminderPage);
        }
    }

    private TextBlock AiNote(string text)
    {
        var note = TextLine(text, 12, TextSecondary);
        note.TextTrimming = TextTrimming.None;
        note.TextWrapping = TextWrapping.Wrap;
        note.Margin = new Thickness(0, 2, 0, 0);
        return note;
    }

    private Button AiButton(string label, string id, Action action, bool enabled = true, bool primary = false)
    {
        var button = ActionButton(label, action, primary);
        button.IsEnabled = enabled;
        button.Margin = new Thickness(6, 0, 0, 0);
        button.Padding = new Thickness(12, 5, 12, 5);
        AutomationProperties.SetAutomationId(button, "ai_" + id);
        return button;
    }

    private void AiSettings()
    {
        if (_aiReport is not AiReport report)
        {
            SectionTitle("正在检测本机客户端和回调…");
            AiWork(_reminders.Inspect);
            return;
        }

        var rows = report.Sources;
        var actions = new StackPanel { Orientation = Orientation.Horizontal };
        actions.Children.Add(AiButton("刷新检测", "refresh", () => AiWork(_reminders.Inspect)));
        var all = AiButton("一键接入", "all", () => AiWork(() => _reminders.Connect("all", true)),
            rows.Any(r => !r.Check.Connected && r.Check.CanChange), true);
        all.ToolTip = "接入本机可用的客户端。跳过已接入、配置冲突或需要先退出的客户端。";
        actions.Children.Add(all);
        actions.Margin = new Thickness(0, 0, 0, 6);
        SectionTitle(rows.Length == 0 ? "检测未完成" : $"已接入 {rows.Count(r => r.Check.Connected)} / {rows.Length}", actions);

        var global = _dock.SelectMany(p => p.Rows).FirstOrDefault(r => r.Key == "badges");
        if (global?.Value == 0)
            Group(Row("消息红点与悬浮提醒已关闭", AiButton("前往设置", "global", () => FocusPage(9)),
                AiNote("开启总开关后，AI 胶囊和测试提醒才会显示。")));

        if (report.Message.Length > 0)
        {
            var feedback = AiNote(report.Message);
            feedback.Margin = new Thickness(5, 6, 6, 4);
            AutomationProperties.SetAutomationId(feedback, "ai_feedback");
            AutomationProperties.SetLiveSetting(feedback, AutomationLiveSetting.Polite);
            Target.Children.Add(feedback);
        }
        foreach (var item in rows)
        {
            var controls = new StackPanel { Orientation = Orientation.Horizontal };
            var test = AiButton("测试", "test_" + item.Id, () =>
            {
                string kind = _testKind;
                AiWork(() => report with { Message = _reminders.Test(item.Id, kind) });
            }, global?.Value != 0);
            test.ToolTip = "模拟一条胶囊提醒，不向客户端发送消息。";
            AutomationProperties.SetName(test, "测试 " + item.Name + " 提醒");
            controls.Children.Add(test);

            bool add = !item.Check.Connected;
            var link = AiButton(add ? "接入" : "解除接入", "connect_" + item.Id,
                () => AiWork(() => _reminders.Connect(item.Id, add)), item.Check.CanChange);
            link.MinWidth = 82;
            AutomationProperties.SetName(link, link.Content + " " + item.Name);
            link.ToolTip = item.Check.CanChange && !add ? "备份原配置，只移除本机 LumaDeck 的接入。" : item.Check.Detail;
            ToolTipService.SetShowOnDisabled(link, true);
            controls.Children.Add(link);

            var toggle = new CheckBox
            {
                Style = (Style)FindResource("SettingsToggle"), IsChecked = item.Enabled && item.CanToggle,
                IsEnabled = item.CanToggle, VerticalAlignment = VerticalAlignment.Center,
                ToolTip = "暂停此来源的 AI 提醒，保留接入配置和 Windows 原生通知。"
            };
            AutomationProperties.SetAutomationId(toggle, "ai_toggle_" + item.Id);
            AutomationProperties.SetName(toggle, item.Name + " 消息提醒");
            toggle.Checked += (_, _) => AiWork(() => _reminders.Toggle(item.Id, true));
            toggle.Unchecked += (_, _) => AiWork(() => _reminders.Toggle(item.Id, false));
            controls.Children.Add(toggle);
            var card = Row(item.Name + "  ·  " + item.Status, controls, AiNote(item.Check.Detail));
            card.MinHeight = 52;
            Group(card);
        }

        if (rows.Length != 0)
            Group(LiteOptions<string>("测试提醒类型", _testKind,
                [("completed", "任务完成"), ("approval", "等待确认"), ("failed", "任务失败")], kind => _testKind = kind,
                AiNote("仅用于测试，实际提醒可同时接收三种状态。")));
        var footer = Row("仅处理任务状态，不读取对话正文",
            AiButton("打开备份", "backups", OpenAiBackups, report.HasBackup),
            AiNote("修改前自动备份。关闭开关会保留接入，解除时只移除本机的接入项。"));
        footer.Margin = new Thickness(5, 4, 5, 0);
        Target.Children.Add(footer);
        if (_aiBusy) SetAiBusy(true);
    }

    private void OpenAiBackups()
    {
        try
        {
            AiFiles.CheckPath(_reminders.Backups);
            if (Directory.Exists(_reminders.Backups))
            {
                Process.Start(new ProcessStartInfo(_reminders.Backups) { UseShellExecute = true });
                return;
            }
        }
        catch { }
        SaveStatus("备份目录暂时无法打开。", true);
    }
}
