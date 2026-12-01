// SPDX-License-Identifier: AGPL-3.0-or-later

using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;

namespace HiccupApp;

public sealed partial class InterceptPane : UserControl
{
    private InterceptModel? model;
    /// Set while the rules bar shows the core's settings, so that it is not
    /// taken as a change to apply.
    private bool showingRules;
    private readonly DispatcherTimer clock = new() { Interval = TimeSpan.FromSeconds(1) };

    public InterceptPane()
    {
        InitializeComponent();
        Editor.Changed += bytes =>
        {
            if (model is not null) model.Edited = bytes;
        };
        Editor.Fix = bytes => model?.Fixed(bytes) ?? bytes;
        // Each item's waiting time.
        clock.Tick += (_, _) =>
        {
            if (model is null) return;
            foreach (var row in model.Items) row.Tick();
        };
    }

    /// Shows `intercept`, once the project is open.
    public async Task Show(InterceptModel intercept)
    {
        if (model is not null) return;
        model = intercept;
        model.RulesChanged += ShowRules;
        model.Changed += Render;
        List.ItemsSource = model.Items;
        clock.Start();
        await model.Load();
    }

    private void ShowRules()
    {
        if (model is null) return;
        showingRules = true;
        RequestsBox.IsChecked = model.Requests;
        ResponsesBox.IsChecked = model.Responses;
        HostsBox.Text = model.Hosts;
        MethodsBox.Text = model.Methods;
        PathBox.Text = model.Path;
        InScopeBox.IsChecked = model.InScope;
        TimeoutBox.Text = model.Timeout;
        OnTimeoutBox.SelectedIndex = model.DropOnTimeout ? 1 : 0;
        showingRules = false;
    }

    private void Render()
    {
        if (model is null) return;
        NoticeBar.Message = model.Notice ?? "";
        NoticeBar.IsOpen = model.Notice is not null;
        ForwardAllButton.IsEnabled = model.Items.Count > 0;
        // Resolved elsewhere (the CLI, a timeout), or held before the pane
        // opened: select the first one.
        if (List.SelectedItem is null && model.Items.Count > 0) List.SelectedIndex = 0;
        if (model.Selected is null && List.SelectedItem is null) ShowItem();
    }

    /// The editor for the selected item, or why there is none.
    private void ShowItem()
    {
        if (model is null) return;
        var item = model.Selected;
        Editor.Visibility = Actions.Visibility = item is null ? Visibility.Collapsed : Visibility.Visible;
        Empty.Visibility = item is null ? Visibility.Visible : Visibility.Collapsed;
        Empty.Text = model.Requests || model.Responses
            ? "Nothing held. Matching messages wait here until you forward or drop them."
            : "Turn on Requests or Responses to hold matching messages here.";
        if (item is null) return;
        Editor.Title = $"Held {item.Summary.Direction} {item.Summary.Id}: edit, then forward or drop";
        Editor.Show(model.Edited, InterceptModel.KindOf(item.Summary), editable: true);
    }

    private async void Selected(object sender, SelectionChangedEventArgs e)
    {
        if (model is null) return;
        var row = List.SelectedItem as PendingRow;
        await model.Select(row?.Summary.Id);
        // Another selection may have come while this one loaded.
        if (List.SelectedItem != row) return;
        ShowItem();
        Render();
    }

    // Ctrl+Enter forwards, Ctrl+Alt+Backspace drops (not Ctrl+Backspace: in
    // the editor, it deletes a word). Taken before the editor, which would
    // handle Enter and Backspace itself, and so keep them from accelerators.
    private async void Shortcut(object sender, KeyRoutedEventArgs e)
    {
        if (model?.Selected is null || !Down(VirtualKey.Control)) return;
        if (e.Key == VirtualKey.Enter && !Down(VirtualKey.Menu))
        {
            e.Handled = true;
            await model.Forward();
        }
        else if (e.Key == VirtualKey.Back && Down(VirtualKey.Menu))
        {
            e.Handled = true;
            await model.Drop();
        }
    }

    private static bool Down(VirtualKey key) =>
        InputKeyboardSource.GetKeyStateForCurrentThread(key).HasFlag(Windows.UI.Core.CoreVirtualKeyStates.Down);

    private async void ApplyOnEnter(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter) await Apply();
    }

    private async void ApplyToggle(object sender, RoutedEventArgs e) => await Apply();

    private async void ApplyOnTimeout(object sender, SelectionChangedEventArgs e)
    {
        if (!showingRules) await Apply();
    }

    private async Task Apply()
    {
        if (model is null) return;
        model.Requests = RequestsBox.IsChecked == true;
        model.Responses = ResponsesBox.IsChecked == true;
        model.Hosts = HostsBox.Text;
        model.Methods = MethodsBox.Text;
        model.Path = PathBox.Text;
        model.InScope = InScopeBox.IsChecked == true;
        model.Timeout = TimeoutBox.Text;
        model.DropOnTimeout = OnTimeoutBox.SelectedIndex == 1;
        await model.Apply();
        if (model.Selected is null) ShowItem();
    }

    private void ToggleFix(object sender, RoutedEventArgs e)
    {
        if (model is null) return;
        model.FixContentLength = FixBox.IsChecked == true;
        if (model.FixContentLength && model.Selected is { } item && model.Edited is { } edited)
        {
            model.Edited = model.Fixed(edited);
            Editor.Show(model.Edited, InterceptModel.KindOf(item.Summary), editable: true);
        }
    }

    private async void ForwardItem(object sender, RoutedEventArgs e)
    {
        if (model is not null) await model.Forward();
    }

    private async void DropItem(object sender, RoutedEventArgs e)
    {
        if (model is not null) await model.Drop();
    }

    private async void ForwardAll(object sender, RoutedEventArgs e)
    {
        if (model is not null) await model.ForwardAll();
    }
}
