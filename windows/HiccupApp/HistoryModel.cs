// SPDX-License-Identifier: AGPL-3.0-or-later

using System.Collections.ObjectModel;
using uniffi.hiccup_control;
using uniffi.hiccup_ffi;
using Windows.ApplicationModel.DataTransfer;

namespace HiccupApp;

/// One row, with its cells as text.
public sealed class HistoryRow(HistorySummary s)
{
    public HistorySummary Summary { get; } = s;
    public string Id => Summary.Id.ToString();
    public string Method => Summary.Method;
    public string Host => HistoryModel.HostOf(Summary.Upstream);
    /// Without scheme and host, as the server got it (the Host column has
    /// the host): `http://host/a?b` is `/a?b`.
    public string Target => HistoryModel.PathOf(Summary.Target);
    public string Status => Summary.Status?.ToString() ?? (Summary.Error is null ? "" : "failed");
    public string Mime => Summary.Mime ?? "";
    public string Size => Summary.ResponseSize is { } n ? $"{n:N0} B" : "";
    public string Time => $"{Summary.DurationMs} ms";
}

/// The project's recorded exchanges, newest first, loaded a page at a time,
/// and kept up to date as the proxy records more. Used on the UI thread.
public sealed class HistoryModel(Hiccup hiccup)
{
    // The filter bar: empty fields match everything.
    public string Host { get; set; } = "";
    public string Method { get; set; } = "";
    public string Status { get; set; } = "";
    public string Mime { get; set; } = "";
    public string Search { get; set; } = "";
    public bool InScope { get; set; }

    public ObservableCollection<HistoryRow> Items { get; } = [];
    /// What the last action did, or why it failed.
    public event Action<string>? Notice;

    private const uint PageSize = 500;
    private bool loadingOlder;
    /// No older exchange matches the filter.
    private bool complete;
    private bool refreshing;
    private bool refreshAgain;

    /// Lists again from the newest, e.g. after the filter changed.
    public async Task Reload()
    {
        Items.Clear();
        complete = false;
        await LoadOlder();
    }

    /// The next page, once the list is scrolled near its end.
    public async Task LoadOlder()
    {
        if (loadingOlder || complete) return;
        loadingOlder = true;
        try
        {
            var page = await hiccup.HistoryList(Params(before: Items.LastOrDefault()?.Summary.Id));
            foreach (var s in page.Items) Items.Add(new HistoryRow(s));
            complete = page.Items.Length < PageSize;
        }
        catch (HiccupException e)
        {
            Notice?.Invoke(Describe(e));
        }
        finally
        {
            loadingOlder = false;
        }
    }

    /// Adds what was recorded since the newest shown (`history.recorded`).
    /// Calls that arrive while one runs are folded into one more.
    public async Task Refresh()
    {
        if (refreshing)
        {
            refreshAgain = true;
            return;
        }
        refreshing = true;
        try
        {
            do
            {
                refreshAgain = false;
                if (Items.FirstOrDefault() is not { } first)
                {
                    // Empty so far: the first load found nothing, so it is
                    // no longer complete.
                    complete = false;
                    await LoadOlder();
                    continue;
                }
                var newest = first.Summary.Id;
                var newer = new List<HistorySummary>();
                ulong? before = null;
                // Newest first: page down to the newest shown.
                while (true)
                {
                    var page = await hiccup.HistoryList(Params(before, after: newest));
                    newer.AddRange(page.Items);
                    if (page.Items.Length < PageSize) break;
                    before = page.Items[^1].Id;
                }
                for (var i = 0; i < newer.Count; i++) Items.Insert(i, new HistoryRow(newer[i]));
            } while (refreshAgain);
        }
        catch (HiccupException e)
        {
            Notice?.Invoke(Describe(e));
        }
        finally
        {
            refreshing = false;
        }
    }

    /// The exchange `id`, with its messages; null if it cannot be read.
    public async Task<HistoryItem?> Show(ulong id)
    {
        try
        {
            return await hiccup.HistoryShow(id);
        }
        catch (HiccupException e)
        {
            Notice?.Invoke(Describe(e));
            return null;
        }
    }

    public Task SendToRepeater(HistoryRow row) => Act(async () =>
    {
        var tab = await hiccup.RepeaterNew(new RepeaterNewParams(FromHistory: row.Summary.Id));
        return $"Sent to Repeater as tab {tab.Id}, {tab.Name}.";
    });

    public Task CopyRawRequest(HistoryRow row) => Act(async () =>
    {
        var item = await hiccup.HistoryShow(row.Summary.Id);
        Copy(System.Text.Encoding.UTF8.GetString(item.Received));
        return $"Copied request {row.Summary.Id} as text, as the proxy received it.";
    });

    public Task CopyAsCurl(HistoryRow row) => Act(async () =>
    {
        var item = await hiccup.HistoryShow(row.Summary.Id);
        var s = item.Summary;
        Copy(HiccupFfiMethods.CurlCommand(item.Forwarded, s.Tls, s.Upstream));
        return "Copied the request as a curl command.";
    });

    public async Task AddHostToScope(HistoryRow row)
    {
        var host = row.Host;
        var rule = new ScopeRuleParams(Host: host);
        await Act(async () =>
        {
            if ((await hiccup.ScopeList()).Rules.Contains(rule)) return $"{host} is already in the scope.";
            await hiccup.ScopeAdd(rule);
            return $"Added {host} to the scope: \"In scope\" now shows its exchanges.";
        });
        if (InScope) await Reload();
    }

    /// Writes what the filter matches, as `hiccup history export` does.
    public Task Export(string path) => Act(async () =>
    {
        var count = await hiccup.HistoryExport(Params(before: null), path);
        return $"Exported {count} exchanges to {Path.GetFileName(path)}.";
    });

    /// A request target without its scheme and host: `http://host/a?b`
    /// (absolute-form, plain HTTP through a proxy) is `/a?b`.
    public static string PathOf(string target)
    {
        var scheme = target.IndexOf("://", StringComparison.Ordinal);
        if (scheme < 0) return target;
        var slash = target.IndexOf('/', scheme + 3);
        return slash < 0 ? "/" : target[slash..];
    }

    /// The upstream host, without its port.
    public static string HostOf(string upstream)
    {
        var colon = upstream.LastIndexOf(':');
        return colon < 0 ? upstream : upstream[..colon];
    }

    private HistoryListParams Params(ulong? before, ulong? after = null)
    {
        static string? Text(string s) => string.IsNullOrWhiteSpace(s) ? null : s.Trim();
        return new HistoryListParams(
            Host: Text(Host),
            Method: Text(Method)?.ToUpperInvariant(),
            Status: ushort.TryParse(Text(Status), out var status) ? status : null,
            Mime: Text(Mime),
            Search: Text(Search),
            InScope: InScope,
            Before: before,
            After: after,
            Limit: PageSize);
    }

    private async Task Act(Func<Task<string>> action)
    {
        try
        {
            Notice?.Invoke(await action());
        }
        catch (HiccupException e)
        {
            Notice?.Invoke(Describe(e));
        }
    }

    private static void Copy(string text)
    {
        var package = new DataPackage();
        package.SetText(text);
        Clipboard.SetContent(package);
    }

    private static string Describe(Exception e) => e is HiccupException.Failed f ? f.message : e.Message;
}
