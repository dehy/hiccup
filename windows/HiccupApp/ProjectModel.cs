// SPDX-License-Identifier: AGPL-3.0-or-later

using Microsoft.UI.Dispatching;
using uniffi.hiccup_control;
using uniffi.hiccup_ffi;

namespace HiccupApp;

/// One open project: its instance, served to the CLI, and what the window
/// shows of it. `Changed` is raised on the UI thread.
public sealed class ProjectModel(string path, DispatcherQueue ui)
{
    /// The name the CLI selects it by: `hiccup --instance NAME …`.
    public string Name { get; } = InstanceName(path);
    public ProxyStatus? Proxy { get; private set; }
    public string? Error { get; private set; }
    /// Why the CLI cannot drive this window, if it cannot.
    public string? Unserved { get; private set; }
    /// The CLI stopped the instance (`hiccup instance stop`).
    public bool Stopped { get; private set; }
    public event Action? Changed;
    /// The recorded exchanges, once the project is open.
    public HistoryModel? History { get; private set; }
    /// The intercept queue, once the project is open.
    public InterceptModel? Intercept { get; private set; }

    private Hiccup? hiccup;
    private Subscription? subscription;

    /// A registry name from the file name: letters, digits, `-` and `_`, at
    /// most 32 characters. The same rule as the macOS app.
    public static string InstanceName(string path)
    {
        var name = new string(Path.GetFileNameWithoutExtension(path).ToLowerInvariant()
            .Select(c => c is >= 'a' and <= 'z' or >= '0' and <= '9' or '-' or '_' ? c : '-')
            .Take(32).ToArray());
        return name.Length == 0 ? "app" : name;
    }

    public async Task Open()
    {
        if (hiccup is not null) return;
        try
        {
            var dataDir = HiccupFfiMethods.DefaultDataDir() ?? Path.GetTempPath();
            hiccup = new Hiccup(Name, dataDir, path);
            History = new HistoryModel(hiccup);
            Intercept = new InterceptModel(hiccup);
            subscription = hiccup.Subscribe(new Listener(e => ui.TryEnqueue(() => Handle(e))));
            Proxy = await hiccup.ProxyStatus();
            // The window works without the CLI: a registry failure is a warning.
            try
            {
                await hiccup.Serve(Environment.GetEnvironmentVariable("HICCUP_RUNTIME_DIR"));
            }
            catch (Exception e)
            {
                Unserved = Describe(e);
            }
            _ = WatchStopped(hiccup);
        }
        catch (Exception e)
        {
            Error = Describe(e);
        }
        Changed?.Invoke();
    }

    public async Task ToggleProxy()
    {
        if (hiccup is null) return;
        Error = null;
        try
        {
            Proxy = Proxy?.Running == true
                ? await hiccup.ProxyStop()
                : (await hiccup.ProxyStart(new ProxyStartParams(Listen: ["127.0.0.1:8080"]))).Proxy;
        }
        catch (Exception e)
        {
            Error = Describe(e);
        }
        Changed?.Invoke();
    }

    /// Stops the proxy and the control server, and writes the history.
    public async Task Close()
    {
        subscription?.Cancel();
        subscription = null;
        if (hiccup is { } h)
        {
            hiccup = null;
            try { await h.Close(); } catch (HiccupException) { }
        }
    }

    private async Task WatchStopped(Hiccup h)
    {
        try { await h.Stopped(); } catch (HiccupException) { }
        if (hiccup != h) return; // closed by the window
        await Close();
        Stopped = true;
        Changed?.Invoke();
    }

    private void Handle(Event e)
    {
        switch (e)
        {
            case Event.ProxyState state:
                Proxy = state.Event;
                Changed?.Invoke();
                break;
            case Event.HistoryRecorded:
                _ = History?.Refresh();
                break;
            case Event.InterceptPending or Event.InterceptResolved:
                _ = Intercept?.Refresh();
                break;
            case Event.Lagged:
                _ = History?.Refresh();
                _ = Intercept?.Refresh();
                break;
        }
    }

    private static string Describe(Exception e) => e is HiccupException.Failed f ? f.message : e.Message;

    /// Hands the core's events, on its threads, to a closure.
    private sealed class Listener(Action<Event> handler) : EventListener
    {
        public void OnEvent(Event @event) => handler(@event);
    }
}
