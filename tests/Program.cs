using System;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using ZoomerRadio;

class Program
{
    static int checks;
    static void Check(bool success, string what)
    {
        if (!success) throw new Exception(what);
        Console.WriteLine("OK " + what);
        checks++;
    }

    static void Reject(Action action, string what)
    {
        try { action(); }
        catch (Exception e) when (e is IOException || e is InvalidDataException || e is UnauthorizedAccessException)
        { Check(true, what); return; }
        throw new Exception("Expected rejection: " + what);
    }

    static void Render(MainWindow window, string output, int width = 952, int height = 670)
    {
        var grid = (FrameworkElement)window.Content;
        var size = new Size(width, height);
        grid.Margin = new Thickness(24,16,24,16);
        size = new Size(width + 48, height + 32);
        grid.Measure(size);
        grid.Arrange(new Rect(size));
        grid.UpdateLayout();
        var bitmap = new RenderTargetBitmap(width + 48, height + 32, 96, 96, PixelFormats.Pbgra32);
        var background = new DrawingVisual();
        using (var ctx = background.RenderOpen())
        {
            ctx.DrawRectangle(window.Background, null, new Rect(0,0,width+48,height+32));

        }
        bitmap.Render(background);
        bitmap.Render(grid);
        var enc = new PngBitmapEncoder();
        enc.Frames.Add(BitmapFrame.Create(bitmap));
        using (var outputStream = File.Create(output)) enc.Save(outputStream);
    }

    static void Click(Button button) => button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));

    [STAThread]
    static int Main(string[] args)
    {
        var root = Path.Combine(Path.GetTempPath(), "Zoomer тест " + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(root);
        try
        {
            var app = new Application();
            var install = new Installation(root);
            install.Apply(true, false);
            Check(File.ReadAllBytes(install.Mod).SequenceEqual(File.ReadAllBytes("asi/target/release/zoomer_radio.dll")), "embedded ASI equals release DLL");
            Check(new Installation(root).Stations.Count == 0, "fresh install, no fake stations");
            Check(Installation.Resource("LICENSES.txt").Length > 10000, "license notices included");
            var pic = Installation.LoadIcon("assets/icon.png");
            File.WriteAllText(Path.Combine(root, "Эфир.pls"), "[playlist]\nFile1=https://example.com/live?x=y");
            Directory.CreateDirectory(Path.Combine(root, "Rock'n'Roll"));
            File.WriteAllBytes(Path.Combine(root, "Rock'n'Roll", "test.MP3"), new byte[0]);
            string title = "Радио \"Тест\" #1 '";
            install.Stations.Add(new Station { Name = title, Source = "https://example.com/live?x=a#b", Picture = pic, Volume = -20, Metadata = false });
            install.Stations.Add(new Station { Name = "Эфир", Source = "Эфир.pls", Kind = InputKind.File });
            install.Stations.Add(new Station { Name = "Мой MP3", Source = "Rock'n'Roll", Kind = InputKind.Folder });
            install.Stations.Add(new Station { Name = "One", Source = @"Rock'n'Roll\test.MP3", Kind = InputKind.File });
            for (int i = 4; i < 8; i++) install.Stations.Add(new Station { Name = i.ToString(), Source = "http://127.0.0.1:8000/" + i });
            install.Apply(false, true);
            var reloaded = new Installation(root);
            var st = reloaded.Stations;
            Check(st.Count == 8 && st[0].Name == title && st[0].Volume == -20 && !st[0].Metadata && st[0].Source.EndsWith("#b"), "eight stations, escapes, volume and metadata");
            Check(File.ReadAllBytes(Path.Combine(root, st[0].Icon)).SequenceEqual(pic), "self-contained PNG");
            Check(st[1].Kind == InputKind.File && st[2].Kind == InputKind.Folder && st[3].Kind == InputKind.File && st[3].Source == @"Rock'n'Roll\test.MP3", "all source types and Windows paths");
            Check(RadioConfig.Parse(File.ReadAllText("radio.toml"), root).Count == 1, "manual configuration template");
            foreach (var text in new[] { "#EXTM3U\n#EXTINF:-1,Radio\nhttps://x.ru:8000/radio", "[InternetShortcut]\nURL=https://x.ru:8000/radio", "https://x.ru:8000/radio" })
            {
                var path = Path.Combine(root, "sample.txt");
                File.WriteAllText(path, text);
                Check(RadioConfig.StreamLink(path) == "https://x.ru:8000/radio", "stream descriptor");
            }
            var before = File.ReadAllBytes(install.Config);
            var outputDir = Environment.GetEnvironmentVariable("ZOOMER_TEST_OUTPUT");
            if (!string.IsNullOrEmpty(outputDir)) File.WriteAllBytes(Path.Combine(outputDir, "radio.test.toml"), before);
            Check(Enumerable.Range(0,Artwork.Names.Length).All(i => Installation.Decode(Artwork.Create(i)).PixelWidth == 256), "gallery PNGs");
            st.Add(st[0]);
            Reject(() => reloaded.Apply(false,true), "reject ninth station");
            st.RemoveAt(8);
            st[1].Source = "missing.pls";
            Reject(() => reloaded.Apply(false,true), "reject missing file");
            st[1].Source = "Эфир.pls";
            st[0].Source = "ftp://example.com";
            Reject(() => reloaded.Apply(false,true), "reject malformed stream URL");
            Check(File.ReadAllBytes(install.Config).SequenceEqual(before), "bad settings leave file intact");
            foreach (string bad in new[] { "name = 'oops'", "[[stations]]\nsource='foo'\nname='FM'\nname='X'", "[[stations]]\nname='FM'\nsource='foo'\nfuture=true" })
                Reject(() => RadioConfig.Parse(bad, root), "reject unsupported TOML");
            string legacy = "# keep\nname='Old'\nselected=1\n[[streams]]\nname='A'\nurl='http://a'\n[[streams]]\nname='B'\nurl='https://b'";
            File.WriteAllText(install.Config, legacy);
            Reject(() => install.Apply(false, true), "guard external edits");
            var old = new Installation(root);
            Check(old.Stations.Count == 2 && old.Stations[0].Name == "B", "legacy import, selected first");
            File.WriteAllText(old.Mod,"previous");
            old.Apply(true, false);
            Check(File.ReadAllText(old.Config) == legacy && Directory.GetFiles(root,"zoomer_radio.asi.*.bak").Any(p => File.ReadAllText(p) == "previous"), "upgrade preserves config and old mod");
            old.Apply(false,true);
            Check(Directory.GetFiles(root,"radio.toml.*.bak").Any(p => File.ReadAllText(p) == legacy), "config backup");
            var rollback = Path.Combine(root,"rollback");
            Directory.CreateDirectory(rollback);
            var badTarget = new Installation(rollback);
            Directory.CreateDirectory(badTarget.Config);
            File.WriteAllText(badTarget.Mod, "old");
            Reject(() => badTarget.Apply(true,false), "simulate write failure");
            Check(File.ReadAllText(badTarget.Mod) == "old","rollback on failure");
            var window = new MainWindow(false);
            if (args.Length != 0) Render(window, Path.Combine(args[0],"start.png"));
            var mods = Path.Combine(root,"mods");
            Directory.CreateDirectory(mods);
            window.OpenFolder(mods);
            Click(window.Add);
            window.StationName.Text = "Night Drive";
            window.Source.Text = "https://radio.example.org/live";
            window.Volume.Value = -3;
            window.ChooseArt(Artwork.Create(0));
            Click(window.Save);
            Check(new Installation(mods).Stations.Single().Name == "Night Drive" && !window.Save.IsEnabled, "UI install and save");
            Click(window.Add);
            window.LocalFile.IsChecked = true;
            window.StationName.Text = "Город FM";
            window.ChooseArt(Artwork.Create(5));
            window.Source.Text = @"D:\Radio\city.m3u";
            Click(window.Add);
            window.Music.IsChecked = true;
            window.StationName.Text = "В дороге";
            window.ChooseArt(Artwork.Create(3));
            window.Source.Text = @"D:\Music\Drive";
            Click(window.Up);
            Check(window.List.SelectedIndex == 1 && window.Music.IsChecked == true, "UI reorder, edit folder");
            window.List.SelectedIndex = 0;
            Check(window.Web.IsChecked == true && window.Volume.Value == -3 && window.Source.Text.EndsWith("/live"), "UI preserves independent settings");
            if (args.Length != 0)
            {
                window.FolderPath.Text = @"D:\Games\GTA VI\Larp\mods";
                Render(window, Path.Combine(args[0],"launcher.png"));
                Render(window, Path.Combine(args[0],"small.png"),812,534);
            }
            File.WriteAllBytes(install.Config, before);
            window.OpenFolder(root);
            Check(window.List.Items.Count == 8 && !window.Add.IsEnabled, "UI disables ninth station");
            Console.WriteLine("PASS " + checks);
            return 0;
        }
        catch (Exception e) { Console.Error.WriteLine(e); return 1; }
        finally { Directory.Delete(root, true); }
    }
}
