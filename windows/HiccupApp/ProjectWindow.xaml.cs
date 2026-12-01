// SPDX-License-Identifier: AGPL-3.0-or-later

using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace HiccupApp;

public sealed partial class ProjectWindow : Window
{
    private readonly ProjectModel model;

    public ProjectWindow(string path)
    {
        InitializeComponent();
        Title = Path.GetFileNameWithoutExtension(path);
        App.Resize(this, 1100, 640);
        model = new ProjectModel(path, DispatcherQueue);
        model.Changed += Render;
        HistoryPane.Owner = this;
        Nav.SelectedItem = Nav.MenuItems[0];
        // Once the window exists, whether or not it is in the foreground.
        DispatcherQueue.TryEnqueue(async () => await model.Open());
        Closed += CloseModel;
    }

    private bool closed;

    // The app ends with its last window: keep this one until the core has
    // written the history, then close it.
    private async void CloseModel(object sender, WindowEventArgs e)
    {
        if (closed) return;
        e.Handled = true;
        await model.Close();
        closed = true;
        Close();
    }

    private void Render()
    {
        Stopped.Visibility = model.Stopped ? Visibility.Visible : Visibility.Collapsed;
        Controls.Visibility = model.Stopped ? Visibility.Collapsed : Visibility.Visible;
        var running = model.Proxy?.Running == true;
        ProxyState.Text = running ? $"Listening on {string.Join(", ", model.Proxy!.Listen)}" : "Stopped";
        Toggle.Content = running ? "Stop" : "Start";
        Toggle.IsEnabled = model.Proxy is not null;
        Terminal.Text = model.Unserved is { } why
            ? $"Unavailable: {why}"
            : $"hiccup --instance {model.Name} proxy start";
        Error.Text = model.Error ?? "";
        if (model.History is { } history) _ = HistoryPane.Show(history);
        if (model.Intercept is { } intercept) _ = InterceptPane.Show(intercept);
    }

    private async void ToggleProxy(object sender, RoutedEventArgs e) => await model.ToggleProxy();

    private async void Choose(object sender, RoutedEventArgs e) =>
        await App.Open(this, (string)((MenuFlyoutItem)sender).Tag);

    private void Navigate(NavigationView sender, NavigationViewSelectionChangedEventArgs args)
    {
        var pane = (string)((NavigationViewItem)args.SelectedItem).Tag;
        ProxyPane.Visibility = pane == "proxy" ? Visibility.Visible : Visibility.Collapsed;
        HistoryPane.Visibility = pane == "history" ? Visibility.Visible : Visibility.Collapsed;
        InterceptPane.Visibility = pane == "intercept" ? Visibility.Visible : Visibility.Collapsed;
        // The CLI may have changed the rules since: read them again (#106).
        if (pane == "intercept") _ = model.Intercept?.Load();
        Planned.Visibility = pane is "repeater" or "settings" ? Visibility.Visible : Visibility.Collapsed;
        Planned.Text = pane == "repeater"
            ? "Repeater tabs come to the app in M6. `hiccup repeater` works today."
            : "Settings come to the app in M7. `hiccup config` works today.";
    }
}
