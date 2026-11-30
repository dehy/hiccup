// SPDX-License-Identifier: AGPL-3.0-or-later

// The Windows app: a window per project, each one a Hiccup instance that the
// CLI can drive (ADR 0004). The app ends when its last window closes.

using Microsoft.UI.Xaml;
using Microsoft.Windows.Storage.Pickers;

namespace HiccupApp;

public partial class App : Application
{
    public App()
    {
        InitializeComponent();
        // A WinExe has no console: a launch script that redirects it sees why it crashed.
        UnhandledException += (_, e) => Console.Error.WriteLine(e.Exception);
    }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        // `Hiccup.exe path\to\project.hiccup` opens it, e.g. from a script.
        var project = Environment.GetCommandLineArgs().Skip(1)
            .FirstOrDefault(a => a.EndsWith(".hiccup", StringComparison.OrdinalIgnoreCase));
        Show(project is null ? new WelcomeWindow() : new ProjectWindow(Path.GetFullPath(project)));
    }

    /// Sizes `window` in device-independent pixels: AppWindow counts
    /// physical ones, which a scaled display makes smaller.
    public static void Resize(Window window, int width, int height)
    {
        var scale = GetDpiForWindow(WinRT.Interop.WindowNative.GetWindowHandle(window)) / 96.0;
        window.AppWindow.Resize(new Windows.Graphics.SizeInt32((int)(width * scale), (int)(height * scale)));
    }

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr hwnd);

    public static void Show(Window window)
    {
        window.AppWindow.SetIcon(Path.Combine(AppContext.BaseDirectory, "Assets", "Hiccup.ico"));
        window.Activate();
    }

    /// A new project in the per-user temporary directory. The random suffix
    /// keeps each one's instance name unique.
    public static string TemporaryProject() =>
        Path.Combine(Path.GetTempPath(), $"temporary-{Guid.NewGuid().ToString("N")[..8]}.hiccup");

    /// Asks for a new project file to create, or an existing one to open.
    public static async Task<string?> ChooseProject(Window owner, bool create)
    {
        if (create)
        {
            var save = new FileSavePicker(owner.AppWindow.Id) { SuggestedFileName = "Untitled" };
            save.FileTypeChoices.Add("Hiccup project", [".hiccup"]);
            return (await save.PickSaveFileAsync())?.Path;
        }
        var open = new FileOpenPicker(owner.AppWindow.Id);
        open.FileTypeFilter.Add(".hiccup");
        return (await open.PickSingleFileAsync())?.Path;
    }

    /// File > New Temporary Project, New Project… and Open Project…, or the
    /// welcome window's buttons: opens the project in a new window.
    public static async Task Open(Window owner, string choice)
    {
        var path = choice == "temporary" ? TemporaryProject() : await ChooseProject(owner, choice == "new");
        if (path is null) return;
        Show(new ProjectWindow(path));
        if (owner is WelcomeWindow) owner.Close();
    }
}
