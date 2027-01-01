using System.Text.Json;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;

namespace BrimDeck;

// Only the active Dock controls, integer values and resolved appearance cross
// the bridge. Paths, account details and config files stay with their owner.
public sealed partial class SettingsWindow
{
    private sealed record DockRow(string Kind, string Key, string Label, string Hint = "",
        int Value = 0, string[]? Options = null, int Min = 0, int Max = 0, string Unit = "");
    private sealed record DockGroup(string Title, DockRow[] Rows);
    private sealed record Snapshot(DockGroup[] Pages, DockLook Look, JsonElement Portable);
    private JsonElement _portable;
    private string _transferStatus = "";
    private TextBlock? _transferLine;
    private static readonly JsonSerializerOptions WireFormat = new(JsonSerializerDefaults.Web);
    private DockGroup[] _dock = [];
    private string? _lastSnapshot;
    private bool _palettePending;
    private readonly DispatcherTimer _refreshDock = new() { Interval = TimeSpan.FromMilliseconds(100) };

    private void SetupDock()
    {
        _refreshDock.Tick += (_, _) =>
        {
            // Keep the current controls alive through the entire slider drag.
            if (Mouse.Captured is not null || _page != _selectedPage) return;
            _refreshDock.Stop();
            if (!IsLoaded) return;
            if (_palettePending)
            {
                _palettePending = false;
                RebuildTheme();
            }
            else if (_page >= GeneralPage || _page == IslandPage || _page == UsageSettingsPage || Searching)
                ShowPage(_page);
        };
        Closed += (_, _) => _refreshDock.Stop();
    }

    internal void ApplySnapshot(string json)
    {
        if (_lastSnapshot == json) return;
        try
        {
            var next = JsonSerializer.Deserialize<Snapshot>(json, WireFormat);
            if (next?.Pages.Length != AiReminderPage - GeneralPage || next.Look is null ||
                next.Pages.Where((p, i) => p.Title != _pages[GeneralPage + i]).Any())
            {
                SaveStatus("底栏与设置组件版本不一致，请重新安装同一版本。", true);
                return;
            }
            bool first = _lastSnapshot is null;
            _lastSnapshot = json;
            _palettePending |= next.Look != _look;
            _look = next.Look;
            _dock = next.Pages;
        _portable = next.Portable;
            if (first)
            {
                _palettePending = false;
                RebuildTheme();
                if (IsLoaded) FitDock(true);
            }
            else _refreshDock.Start();
        }
        catch (JsonException) { SaveStatus("无法读取底栏设置，请重新打开设置。", true); }
    }

    private void DockPage(int page)
    {
        if (_dock.Length <= page - GeneralPage)
        {
            _content.Children.Add(TextLine("正在读取桌面设置…", 13, TextSecondary));
            return;
        }
        var items = _dock[page - GeneralPage].Rows;
        if (page == GeneralPage) { GeneralSettings(items); return; }
        foreach (var item in items)
        {
            if (item.Kind == "section") SectionTitle(item.Label);
            else if (item.Kind == "note")
            {
                var note = TextLine(item.Label, 12.5, TextSecondary);
                note.TextWrapping = TextWrapping.Wrap;
                note.Margin = new Thickness(4, 3, 4, 5);
                _content.Children.Add(note);
            }
            else if (BuildRow(item) is { } row) Group(row);
        }
    }

    private FrameworkElement? BuildRow(DockRow item)
    {
        void Send(int value) => _app.SendSetting(FormattableString.Invariant($"{item.Key} {value}"));
        FrameworkElement? control = item.Kind switch
        {
            "toggle" => Toggle(item.Label, item.Value != 0, on => Send(on ? 1 : 0),
                help: string.IsNullOrEmpty(item.Hint) ? null : item.Hint),
            "slider" => Adjustment(item.Label, item.Value, item.Min, item.Max, item.Unit, v => Send((int)Math.Round(v))),
            "button" when item.Options is { Length: > 0 } => Row(item.Label, ActionButton(item.Options[0], () => Send(0))),
            "pick" when item.Options is { Length: > 0 } => DockChoices(item, item.Options, Send),
            _ => null
        };
        if (control is null) return null;
        AutomationProperties.SetAutomationId(control, "deck_" + item.Key);
        if (item.Kind != "toggle" && !string.IsNullOrEmpty(item.Hint)) control.ToolTip = item.Hint;
        return control;
    }

    private void GeneralSettings(DockRow[] rows)
    {
        var layout = rows.First(r => r.Key == "layout");
        SectionTitle(layout.Label);
        LayoutChoices(layout, rows.Any(r => r.Key == "classic_island" && r.Value == 0));
        foreach (var item in rows)
        {
            if (item.Key is "layout" or "quit" or "autostart" or "immersion") continue;
            if (BuildRow(item) is { } row) Group(row);
        }
        var launcher = _dock[2].Rows.FirstOrDefault(r => r.Key == "launcher_at_edge");
        if (launcher is not null && BuildRow(launcher) is { } position) Group(position);
        var immersion = rows.FirstOrDefault(r => r.Key == "immersion");
        if (immersion is not null && BuildRow(immersion) is { } smart) Group(smart);
        var startup = rows.FirstOrDefault(r => r.Key == "autostart");
        var footer = new DockPanel();
        var quit = ActionButton("退出 LumaDeck", () => _app.SendSetting("quit 0"));
        quit.Style = (Style)FindResource("SettingsOutlineButton");
        quit.Margin = new Thickness(16, 0, 0, 0);
        AutomationProperties.SetAutomationId(quit, "deck_quit");
        DockPanel.SetDock(quit, Dock.Right);
        footer.Children.Add(quit);
        footer.Children.Add(startup is not null && BuildRow(startup) is { } a ? a : TextLine("LumaDeck", 13, TextPrimary));
        Group(footer);
        ProfileButtons();
        VersionSettings();
    }

    // Progress can change many times per second. Keep the current controls, focus and scroll
    // position intact, and release the references whenever ShowPageCore rebuilds the page.
    private Action? _refreshUpdates;
    private void RefreshUpdates()
    {
        if (Dispatcher.CheckAccess()) _refreshUpdates?.Invoke();
        else if (!Dispatcher.HasShutdownStarted) Dispatcher.InvokeAsync(RefreshUpdates);
    }

    private void ProfileButtons()
    {
        SectionTitle("设置迁移");
        var actions = new StackPanel { Orientation = Orientation.Horizontal };
        var export = ActionButton("导出设置", () => PickProfile(false));
        var import = ActionButton("导入设置", () => PickProfile(true));
        AutomationProperties.SetAutomationId(export, "deck_profile_export");
        AutomationProperties.SetAutomationId(import, "deck_profile_import");
        import.Margin = new Thickness(8, 0, 0, 0);
        actions.Children.Add(export);
        actions.Children.Add(import);
        Group(Row("布局、外观与应用偏好", actions));
        _transferLine = TextLine("", 12, TextSecondary);
        _transferLine.TextWrapping = TextWrapping.Wrap;
        _transferLine.Margin = new Thickness(4, 2, 4, 5);
        ProfileStatus(_transferStatus);
        _content.Children.Add(_transferLine);
    }

    internal void ProfileStatus(string message)
    {
        _transferStatus = message;
        if (_transferLine is not null)
            _transferLine.Text = message.Length != 0 ? message : "不包含账号、路径、用量记录和 AI 授权。仅合并本机能匹配的应用。";
    }

    private void PickProfile(bool importing)
    {
        const string ext = ".lumadeck.json";
        const int limit = 49152;
        const string filter = "LumaDeck 设置 (*.lumadeck.json)|*.lumadeck.json";
        try
        {
            if (!importing)
            {
                if (_portable.ValueKind != JsonValueKind.Object) { ProfileStatus("请重新打开设置后重试。"); return; }
                var file = new Microsoft.Win32.SaveFileDialog
                {
                    FileName = $"LumaDeck-{DateTime.Now:yyyyMMdd-HHmmss}{ext}", DefaultExt = ext,
                    Filter = filter, AddExtension = true, OverwritePrompt = true, Title = "导出 LumaDeck 设置"
                };
                if (file.ShowDialog(this) != true) return;
                if (!file.FileName.EndsWith(ext, StringComparison.OrdinalIgnoreCase))
                { ProfileStatus("请使用 .lumadeck.json 扩展名。"); return; }
                byte[] data = JsonSerializer.SerializeToUtf8Bytes(_portable);
                if (data.Length > limit) { ProfileStatus("设置过大，未导出文件。"); return; }
                // Write a sibling file completely before replacing a confirmed destination.
                string temp = file.FileName + "." + Guid.NewGuid().ToString("N") + ".tmp";
                using (var output = new System.IO.FileStream(temp, System.IO.FileMode.CreateNew, System.IO.FileAccess.Write))
                { output.Write(data); output.Flush(true); }
                try { System.IO.File.Move(temp, file.FileName, true); }
                finally { System.IO.File.Delete(temp); }
                ProfileStatus("设置已导出。可将文件复制到另一台电脑。");
                return;
            }
            var source = new Microsoft.Win32.OpenFileDialog
            {
                Filter = filter, CheckFileExists = true, Multiselect = false, Title = "导入 LumaDeck 设置"
            };
            if (source.ShowDialog(this) != true) return;
            byte[] bytes;
            using (var input = new System.IO.FileStream(source.FileName, System.IO.FileMode.Open, System.IO.FileAccess.Read, System.IO.FileShare.Read))
            {
                if (input.Length is < 2 or > limit) throw new JsonException();
                bytes = new byte[(int)input.Length];
                input.ReadExactly(bytes);
            }
            using var json = JsonDocument.Parse(bytes, new JsonDocumentOptions { MaxDepth = 8 });
            if (json.RootElement.ValueKind != JsonValueKind.Object ||
                !json.RootElement.TryGetProperty("format", out var format) || format.ValueKind != JsonValueKind.String ||
                format.GetString() != "LumaDeck.preferences/1") throw new JsonException();
            string line = JsonSerializer.Serialize(json.RootElement);
            if (line.Length > limit) throw new JsonException();
            if (MessageBox.Show(this, "将先备份当前设置，再应用文件中的布局和外观，合并本机能匹配的应用偏好。账号、AI 授权和开机启动项保持不变。继续导入吗？",
                "导入设置", MessageBoxButton.YesNo, MessageBoxImage.Question, MessageBoxResult.No) != MessageBoxResult.Yes) return;
            ProfileStatus("正在检查并备份设置…");
            _app.SendSetting("import-profile " + line);
        }
        catch (JsonException) { ProfileStatus("文件无效或版本不兼容，原设置已保留。"); }
        catch (Exception ex) when (ex is System.IO.IOException or UnauthorizedAccessException or ArgumentException or NotSupportedException)
        { ProfileStatus("无法读写所选文件，请检查位置和访问权限。"); }
    }

    private void VersionSettings()
    {
        if (_app.Updates is not { } updates)
        {
            SectionTitle("版本与更新");
            Group(TextLine("仅正式安装版支持在线更新。", 13, TextSecondary));
            return;
        }

        var notes = ActionButton("查看更新日志", updates.OpenReleaseNotes);
        AutomationProperties.SetAutomationId(notes, "update_notes");
        SectionTitle("版本与更新", notes);
        var status = TextLine(updates.Status, 12, TextSecondary);
        status.TextWrapping = TextWrapping.Wrap;
        status.TextTrimming = TextTrimming.None;
        AutomationProperties.SetAutomationId(status, "update_status");
        var check = ActionButton("检查更新", async () => await updates.CheckAsync());
        check.Style = (Style)FindResource("SettingsOutlineButton");
        AutomationProperties.SetAutomationId(check, "update_action");
        var install = ActionButton("下载更新", async () =>
        {
            if (updates.Ready) await ConfirmUpdateAsync(updates);
            else await updates.DownloadAsync();
        }, primary: true);
        install.Margin = new Thickness(8, 0, 0, 0);
        AutomationProperties.SetAutomationId(install, "update_install");
        var actions = new StackPanel { Orientation = Orientation.Horizontal };
        actions.Children.Add(check);
        actions.Children.Add(install);
        var version = Row($"当前版本  v{updates.CurrentVersion}", actions, status);

        bool reflecting = false;
        var automatic = (CheckBox)Toggle("自动检查更新", updates.AutoCheck,
            on => { if (!reflecting) updates.SetAutoCheck(on); },
            help: "每天从 GitHub 检查一次。关闭后也会停止自动下载。");
        var download = (CheckBox)Toggle("自动下载更新", updates.AutoCheck && updates.AutoDownload,
            on => { if (!reflecting) updates.SetAutoDownload(on); },
            help: "下载后提醒你，确认后才会安装。");
        AutomationProperties.SetAutomationId(automatic, "update_auto_check");
        AutomationProperties.SetAutomationId(download, "update_auto_download");
        Group(version, automatic, download);

        _refreshUpdates = () =>
        {
            reflecting = true;
            try
            {
                automatic.IsChecked = updates.AutoCheck;
                download.IsEnabled = updates.AutoCheck;
                download.IsChecked = updates.AutoCheck && updates.AutoDownload;
                check.IsEnabled = install.IsEnabled = !updates.Busy;
                install.Visibility = updates.NewVersion is null ? Visibility.Collapsed : Visibility.Visible;
                install.Content = updates.Ready ? "立即更新" : "下载更新";
                status.Text = updates.Status;
            }
            finally { reflecting = false; }
        };
        _refreshUpdates();
    }

    private bool _confirmingUpdate;
    internal async Task ConfirmUpdateAsync(UpdateManager updates)
    {
        if (_confirmingUpdate || updates.Busy || !updates.Ready || updates.NewVersion is not { } version) return;
        _confirmingUpdate = true;
        try
        {
            bool confirmed = Confirm($"安装 LumaDeck v{version}？",
                "LumaDeck 将短暂退出并在安装后重新打开。个人设置会保留，期间 Windows 任务栏会恢复显示。",
                "确认安装", danger: false);
            // The dialog ran a nested message loop. Never install a different version than
            // the user just approved, even if a new automatic check has completed.
            if (confirmed && IsVisible && !_app.Exiting && !updates.Busy && updates.Ready && updates.NewVersion == version)
                await updates.InstallAsync();
        }
        finally { _confirmingUpdate = false; }
    }

    private void LayoutChoices(DockRow layout, bool line)
    {
        var cards = new UniformGrid { Columns = 4, Margin = new Thickness(-4, 3, -4, 9) };
        AutomationProperties.SetAutomationId(cards, "deck_layout");
        foreach (var (name, i) in layout.Options!.Select((name, i) => (name, i)))
        {
            var label = i == 1 ? line ? "仅顶部横线" : "仅顶部胶囊" : name;
            var button = new RadioButton
            {
                GroupName = "layout", Style = (Style)FindResource("SettingsChoice"),
                Tag = label, Margin = new Thickness(4, 0, 4, 0), Height = 100, IsChecked = i == layout.Value
            };
            AutomationProperties.SetName(button, label);
            var screen = new Canvas { Width = 78, Height = 48 };
            void Bar(double x, double y, double width, double height, bool well = false)
            {
                var pill = new Border { Width = width, Height = height, CornerRadius = new CornerRadius(height / 2) };
                if (well) pill.Background = Ink("Track");
                else pill.SetBinding(Border.BackgroundProperty, new System.Windows.Data.Binding("Foreground") { Source = button });
                Canvas.SetLeft(pill, x); Canvas.SetTop(pill, y); screen.Children.Add(pill);
            }
            if (i < 2) Bar(27, 3, 24, line ? 2 : 5);
            if (i != 1)
            {
                Bar(i == 3 ? 9 : 18, 33, i == 3 ? 60 : 42, 11, true);
                if (i == 3) Bar(12, 36, 15, 5);
                for (int n = 0; n < 5; n++) Bar((i == 3 ? 31 : 22) + n * 7.5, 36.5, 4, 4);
            }
            button.Content = new Border { Background = Ink("Track"), Width = 78, Height = 48,
                CornerRadius = new CornerRadius(7), Child = screen, Margin = new Thickness(0, 7, 0, 2) };
            button.Checked += (_, _) => { if (i != layout.Value) _app.SendSetting($"layout {i}"); };
            cards.Children.Add(button);
        }
        Target.Children.Add(cards);
    }

    private FrameworkElement DockChoices(DockRow item, string[] options, Action<int> send)
    {
        if (options.Length <= 4 && options.All(label => label.Length <= 5) && options.Sum(s => s.Length) <= 14)
            return LiteOptions(item.Label, item.Value, options.Select((label, i) => (i, label)).ToArray(), send);
        var list = new ComboBox
        {
            Style = (Style)FindResource("SettingsCombo"), Width = 230, MaxDropDownHeight = 360,
            ItemsSource = options, SelectedIndex = item.Value
        };
        AutomationProperties.SetName(list, item.Label);
        list.SelectionChanged += (_, _) => { if (list.SelectedIndex >= 0) send(list.SelectedIndex); };
        return Row(item.Label, list);
    }

    private bool Searching => !string.IsNullOrWhiteSpace(_filter?.Text);

    private FrameworkElement SettingsSearch(string query)
    {
        var field = _filter = new TextBox
        {
            Style = (Style)FindResource("SettingsField"), Padding = new Thickness(37, 0, 10, 0), Text = query
        };
        AutomationProperties.SetName(field, "查找设置");
        var prompt = TextLine("查找设置", 13, TextTertiary);
        prompt.VerticalAlignment = VerticalAlignment.Center;
        prompt.Margin = new Thickness(39, 0, 0, 0);
        prompt.IsHitTestVisible = false;
        prompt.Visibility = query.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
        var icon = Stroke("M 6,1 A 5,5 0 1 1 5.99,1 M 10,10 L 14,14", 14, 14, TextSecondary);
        icon.HorizontalAlignment = HorizontalAlignment.Left;
        icon.Margin = new Thickness(14, 0, 0, 0);
        icon.IsHitTestVisible = false;
        var back = new Grid { Margin = new Thickness(0, 0, 0, 8) };
        back.Children.Add(field);
        back.Children.Add(prompt);
        back.Children.Add(icon);
        field.TextChanged += (_, _) =>
        {
            prompt.Visibility = field.Text.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
            ShowPage(_page);
            SetNavigationSelected(_page, !Searching);
            _scroll.ScrollToTop();
        };
        field.PreviewKeyDown += (_, e) =>
        {
            if (e.Key == Key.Escape && field.Text.Length > 0) { field.Clear(); e.Handled = true; }
        };
        return back;
    }

    private void SearchResults()
    {
        var q = _filter.Text.Trim();
        bool Has(string s) => s.Contains(q, StringComparison.CurrentCultureIgnoreCase);
        if (Has("版本与更新 自动更新 自动检查更新 自动下载更新 检查更新 下载更新 立即更新 更新日志 升级 GitHub"))
            VersionSettings();
        foreach (var (page, keywords) in new[]
        {
            (IslandPage, "顶部灵动岛 收起样式 主题 配色 横线 指示条 刘海 胶囊 字体 动画 额度圆环"),
            (SizePage, "顶部灵动岛 长度 厚度 宽度 高度 自动 大小"),
            (InteractionSettingsPage, "顶部灵动岛 悬停 点击 延迟 右击 滚轮"),
            (MonitorSettingsPage, "进程排行 CPU 内存 温度 网速 实时上传和下载速度 磁盘 存储"),
            (UsageSettingsPage, "Codex Antigravity 反重力 agy CLI OpenCode 同步 额度 实时查询 历史 账号 来源"),
            (AiReminderPage, "通知 消息提醒 AI 任务完成 等待确认 任务失败 回调 插件 Codex Antigravity 反重力 DeepSeek Harness Gemini 接入 备份"),
            (PricingSettingsPage, "价格 费用 模型 成本 计费")
        })
        {
            if (!Has(_pages[page]) && !Has(keywords)) continue;
            var open = ActionButton("打开", () => FocusPage(page));
            open.Style = (Style)FindResource("SettingsOutlineButton");
            Group(Row(NavPage(page) == IslandPage ? "顶部灵动岛 · " + _pages[page] : PageTitle(page), open));
        }
        foreach (var (group, i) in _dock.Select((g, i) => (g, i)))
        {
            var matches = group.Rows.Where(row => row.Kind is not ("section" or "note") &&
                (Has(group.Title) || Has(PageTitle(GeneralPage + i)) || Has(row.Label) || Has(row.Hint) ||
                 row.Options?.Any(Has) == true)).Select(BuildRow).OfType<FrameworkElement>().ToArray();
            if (matches.Length == 0) continue;
            SectionTitle(PageTitle(GeneralPage + i));
            Group(matches);
        }
        if (Target.Children.Count == 0) Target.Children.Add(TextLine("没有找到相关设置", 13.5, TextSecondary));
    }

    private void IslandTabs(int page)
    {
        var tabs = new UniformGrid { Columns = 3 };
        foreach (var (id, label) in new[] { (IslandPage, "外观"), (SizePage, "面板尺寸"), (InteractionSettingsPage, "展开与收起") })
        {
            var option = new RadioButton { Content = label, Style = (Style)FindResource("SettingsSegment"),
                GroupName = "IslandTabs", IsChecked = id == page };
            AutomationProperties.SetName(option, label);
            option.Checked += (_, _) => { if (_page != id) ShowPage(id); };
            tabs.Children.Add(option);
        }
        var strip = SegmentBorder(tabs);
        strip.Margin = new Thickness(0, 3, 0, 5);
        Target.Children.Add(strip);
        if (page != IslandPage || _dock.Length == 0) return;
        foreach (var row in _dock[0].Rows)
            if ((row.Key is "classic_island" or "island_gap" or "island_x") && BuildRow(row) is { } control) Group(control);
    }
}
