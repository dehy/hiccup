// SPDX-License-Identifier: AGPL-3.0-or-later

using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace HiccupApp;

public sealed partial class WelcomeWindow : Window
{
    public WelcomeWindow()
    {
        InitializeComponent();
        App.Resize(this, 640, 360);
    }

    private async void Choose(object sender, RoutedEventArgs e) =>
        await App.Open(this, (string)((Button)sender).Tag);
}
