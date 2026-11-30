// SPDX-License-Identifier: AGPL-3.0-or-later

using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.Windows.Storage.Pickers;
using uniffi.hiccup_control;
using Windows.System;

namespace HiccupApp;

public sealed partial class HistoryPane : UserControl
{
    private HistoryModel? model;

    public HistoryPane()
    {
        InitializeComponent();
    }

    /// The window the export dialog belongs to.
    public Window? Owner { get; set; }

    /// Shows `history`, once the project is open.
    public async Task Show(HistoryModel history)
    {
        if (model is not null) return;
        model = history;
        model.Notice += text =>
        {
            NoticeBar.Message = text;
            NoticeBar.IsOpen = true;
        };
        List.ItemsSource = model.Items;
        RequestView.Visibility = ResponseView.Visibility = Visibility.Collapsed;
        await model.Reload();
    }

    /// The table fills the pane, but is never narrower than this: below it,
    /// the list scrolls sideways.
    private const double MinTableWidth = 900;
    private double tableWidth = MinTableWidth;

    // Rows and header get the table's width, so the columns line up.
    private void FitTable(object sender, SizeChangedEventArgs e)
    {
        tableWidth = Math.Max(MinTableWidth, e.NewSize.Width);
        FollowSideways();
        Header.Width = tableWidth;
        if (List.ItemsPanelRoot is not { } panel) return;
        foreach (var row in panel.Children) ((FrameworkElement)row).Width = tableWidth;
    }

    private ScrollViewer? listScroller;

    // The list's own scroller exists once it is laid out, not when it loads
    // (the pane starts hidden).
    private void FollowSideways()
    {
        if (listScroller is not null || Find<ScrollViewer>(List) is not { } scroller) return;
        listScroller = scroller;
        // While a pan runs, and after any change (a scroll bar, the keyboard).
        scroller.ViewChanging += (_, a) => HeaderScroller.ChangeView(a.NextView.HorizontalOffset, null, null, true);
        scroller.ViewChanged += (_, _) => HeaderScroller.ChangeView(scroller.HorizontalOffset, null, null, true);
    }

    private static T? Find<T>(DependencyObject parent) where T : DependencyObject
    {
        for (var i = 0; i < Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChildrenCount(parent); i++)
        {
            var child = Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChild(parent, i);
            if (child is T found) return found;
            if (Find<T>(child) is { } deeper) return deeper;
        }
        return null;
    }

    // The bar fills the pane down to its fields' minimum widths.
    private void FitBar(object sender, SizeChangedEventArgs e)
    {
        Bar.Width = double.NaN;
        Bar.Measure(new Windows.Foundation.Size(double.PositiveInfinity, double.PositiveInfinity));
        Bar.Width = Math.Max(Bar.DesiredSize.Width, e.NewSize.Width);
    }

    // The end of the list is near: load the next page.
    private async void NearTheEnd(ListViewBase sender, ContainerContentChangingEventArgs args)
    {
        args.ItemContainer.Width = tableWidth;
        if (model is not null && args.ItemIndex >= model.Items.Count - 50) await model.LoadOlder();
    }

    // One exchange selected: show its messages below the list.
    private async void Selected(object sender, SelectionChangedEventArgs e)
    {
        var one = List.SelectedItems.Count == 1 ? List.SelectedItems[0] as HistoryRow : null;
        var item = one is null || model is null ? null : await model.Show(one.Summary.Id);
        // Another selection may have come while this one loaded.
        if (one is not null && (List.SelectedItems.Count != 1 || List.SelectedItems[0] != one)) return;
        var shown = item is null ? Visibility.Collapsed : Visibility.Visible;
        RequestView.Visibility = ResponseView.Visibility = shown;
        NoSelection.Visibility = item is null ? Visibility.Visible : Visibility.Collapsed;
        if (item is null) return;
        // As sent to the server: origin-form, with any edits.
        RequestView.Title = item.Summary.RequestEdited ? "Request, as sent (edited in the intercept queue)" : "Request";
        ResponseView.Title = item.Summary.ResponseEdited ? "Response, as received (edited before it was delivered)" : "Response";
        RequestView.Show(item.Forwarded, MessageKind.Request);
        ResponseView.Show(item.Response, MessageKind.Response);
    }

    private async void ApplyOnEnter(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter) await Apply();
    }

    private async void ApplyScope(object sender, RoutedEventArgs e) => await Apply();

    private async void Clear(object sender, RoutedEventArgs e)
    {
        foreach (var box in new[] { HostBox, MethodBox, StatusBox, MimeBox, SearchBox }) box.Text = "";
        InScopeBox.IsChecked = false;
        await Apply();
    }

    private async Task Apply()
    {
        if (model is null) return;
        model.Host = HostBox.Text;
        model.Method = MethodBox.Text;
        model.Status = StatusBox.Text;
        model.Mime = MimeBox.Text;
        model.Search = SearchBox.Text;
        model.InScope = InScopeBox.IsChecked == true;
        await model.Reload();
    }

    private async void Act(object sender, RoutedEventArgs e)
    {
        if (model is null || sender is not FrameworkElement { DataContext: HistoryRow row, Tag: string action }) return;
        await (action switch
        {
            "repeater" => model.SendToRepeater(row),
            "raw" => model.CopyRawRequest(row),
            "curl" => model.CopyAsCurl(row),
            _ => model.AddHostToScope(row),
        });
    }

    private async void Export(object sender, RoutedEventArgs e)
    {
        if (model is null || Owner is null) return;
        var picker = new FileSavePicker(Owner.AppWindow.Id) { SuggestedFileName = "history" };
        picker.FileTypeChoices.Add("JSON lines", [".jsonl"]);
        if ((await picker.PickSaveFileAsync())?.Path is { } path) await model.Export(path);
    }
}
