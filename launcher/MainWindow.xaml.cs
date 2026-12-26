using System;
using System.ComponentModel;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Microsoft.Win32;
using Forms = System.Windows.Forms;

namespace ZoomerRadio
{
    public partial class MainWindow : Window
    {
        static readonly string Settings = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "ZoomerRadio", "mods.txt");
        static readonly string[] Kinds = { "Интернет-радио", "Файл", "Папка MP3" };
        Installation folder;
        Station active;
        bool dirty, loading, current;
        readonly BitmapImage logo;

        public MainWindow() : this(true) { }

        internal MainWindow(bool remember)
        {
            InitializeComponent();
            logo = new BitmapImage(new Uri("pack://application:,,,/ZoomerRadio;component/logo.png"));
            foreach (int height in new[] {6,13,9,20,30,16,8,19,12,24,36,22,10,14,7,18,26,13,6})
                Wave.Children.Add(new Border { Background = (Brush)FindResource(height >= 19 ? "Coral" : "Mint"),
                    CornerRadius = new CornerRadius(2), Width = 3, Height = height, Margin = new Thickness(2,0,2,0) });
            Refresh(-1);
            if (!remember) return;
            try
            {
                if (File.Exists(Settings)) OpenFolder(File.ReadAllText(Settings).Trim());
            }
            catch (Exception ex) { Notify(ex.Message, true); }
        }

        internal void OpenFolder(string path)
        {
            var next = new Installation(path);
            current = next.Current;
            folder = next;
            FolderPath.Text = folder.Root;
            FolderPath.ToolTip = folder.Root;
            Choose.Content = "Сменить";
            dirty = false;
            Refresh(0);
        }

        bool CanDiscard() => !dirty || MessageBox.Show(this, "Есть несохранённые изменения. Отменить их?",
            "Zoomer Radio", MessageBoxButton.YesNo, MessageBoxImage.Question, MessageBoxResult.No) == MessageBoxResult.Yes;
        void ClosingApp(object sender, CancelEventArgs e) { e.Cancel = !CanDiscard(); }

        void Notify(string msg, bool error = false)
        {
            Status.Text = msg;
            Status.ToolTip = msg;
            Status.Foreground = (Brush)FindResource(error ? "Coral" : "Hint");
        }

        void Problem(Exception e)
        {
            Notify("Действие не выполнено. Проверьте путь и права доступа.", true);
            MessageBox.Show(this, e.Message, "Zoomer Radio", MessageBoxButton.OK, MessageBoxImage.Warning);
        }

        static string PickFolder(string title, string initial)
        {
            using (var dialog = new Forms.FolderBrowserDialog { Description = title, ShowNewFolderButton = true,
                SelectedPath = initial ?? "", RootFolder = Environment.SpecialFolder.Desktop })
                return dialog.ShowDialog() == Forms.DialogResult.OK ? dialog.SelectedPath : null;
        }

        void SelectFolder(object sender, RoutedEventArgs e)
        {
            var path = new TextBox { Text = folder?.Root ?? "", MinWidth = 370, VerticalContentAlignment = VerticalAlignment.Center };
            var browse = new Button { Content = "Обзор…", Margin = new Thickness(8,0,0,0) };
            var accept = new Button { Content = "Открыть", IsDefault = true, Style = (Style)FindResource("Primary"),
                HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0,20,0,0) };
            var row = new DockPanel();
            DockPanel.SetDock(browse, Dock.Right);
            row.Children.Add(browse);
            row.Children.Add(path);
            var panel = new StackPanel { Margin = new Thickness(20) };
            panel.Children.Add(new TextBlock { Text = "Выберите папку mods или вставьте полный путь", Margin = new Thickness(0,0,0,12) });
            panel.Children.Add(row);
            panel.Children.Add(accept);
            var popup = Popup("Папка загрузчика .asi", panel);
            popup.SizeToContent = SizeToContent.WidthAndHeight;
            popup.ResizeMode = ResizeMode.NoResize;
            browse.Click += (s, args) => {
                var value = PickFolder("В эту папку будут установлены zoomer_radio.asi и radio.toml.", path.Text);
                if (value != null) path.Text = value;
            };
            accept.Click += (s, args) => {
                string selected = path.Text.Trim().Trim('"');
                if (!Path.IsPathRooted(selected) || !Directory.Exists(selected))
                {
                    MessageBox.Show(popup, "Укажите полный путь к существующей папке.", "Zoomer Radio");
                    return;
                }
                popup.DialogResult = true;
            };
            popup.Loaded += (s, args) => { path.Focus(); path.SelectAll(); };
            if (popup.ShowDialog() != true || !CanDiscard()) return;
            try
            {
                OpenFolder(path.Text.Trim().Trim('"'));
                try
                {
                    Directory.CreateDirectory(Path.GetDirectoryName(Settings));
                    File.WriteAllText(Settings, folder.Root);
                }
                catch { Notify("Папка открыта. Запомнить её для следующего запуска не удалось.", true); }
            }
            catch (Exception ex) { Problem(ex); }
        }

        Window Popup(string title, FrameworkElement content) => new Window {
            Owner = this, Title = title, Content = content, Background = Background, Foreground = Foreground,
            FontFamily = FontFamily, FontSize = FontSize, Resources = Resources, ShowInTaskbar = false,
            WindowStartupLocation = WindowStartupLocation.CenterOwner
        };

        void Licenses(object sender, RoutedEventArgs e)
        {
            string body = "Zoomer Radio 0.4.0 beta 1  •  Windows x64\n\n" +
                "Для сборки Xbox 1.0.2.1 на ПК нужен совместимый загрузчик .asi. Проверка в игре ещё не проводилась.\n\n" +
                "Выберите папку mods и добавьте до восьми станций. Закройте игру перед записью. Старые версии файлов сохраняются рядом с расширением .bak.\n\n" +
                RadioConfig.Utf8.GetString(Installation.Resource("LICENSES.txt"));
            var view = new TextBox { Text = body, IsReadOnly = true, TextWrapping = TextWrapping.Wrap, VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
                Margin = new Thickness(20), Style = null, Foreground = Foreground, Background = Background, BorderThickness = new Thickness(0) };
            var popup = Popup("О проекте и лицензии", view);
            popup.Width = 680;
            popup.Height = Math.Min(570, Height);
            popup.ShowDialog();
        }

        BitmapSource ImageFor(Station item)
        {
            try
            {
                if (item.Picture != null) return Installation.Decode(item.Picture);
                if (item.Icon.Length > 0) return Installation.Decode(RadioConfig.ReadSmallFile(RadioConfig.FullPath(folder.Root, item.Icon), 16 * 1024 * 1024));
            }
            catch { return null; }
            return logo;
        }

        sealed class Row : INotifyPropertyChanged
        {
            public string Number { get; set; }
            public string Title { get; private set; }
            public string Kind { get; private set; }
            public BitmapSource Icon { get; private set; }
            public event PropertyChangedEventHandler PropertyChanged;
            public void Update(Station item, BitmapSource icon)
            {
                Title = string.IsNullOrWhiteSpace(item.Name) ? "Без названия" : item.Name;
                Kind = Kinds[(int)item.Kind];
                Icon = icon;
                PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(null));
            }
        }

        void Refresh(int index)
        {
            loading = true;
            int n = folder?.Stations.Count ?? 0;
            Counter.Text = n + " / 8";
            NoStations.Visibility = n == 0 ? Visibility.Visible : Visibility.Collapsed;
            Add.IsEnabled = folder != null && n < RadioConfig.Limit;
            State.Text = folder == null ? "" : current ? "Мод установлен" : folder.Installed ? "Другая версия" : "Мод не установлен";
            List.Items.Clear();
            for (int i = 0; i < n; i++)
            {
                var row = new Row { Number = (i + 1).ToString("00") };
                row.Update(folder.Stations[i], ImageFor(folder.Stations[i]) ?? logo);
                List.Items.Add(row);
            }
            List.SelectedIndex = Math.Min(n - 1, index);
            if (List.SelectedItem != null) List.ScrollIntoView(List.SelectedItem);
            loading = false;
            ShowStation();
            ActionState();
        }

        void ActionState()
        {
            Save.IsEnabled = folder != null && (dirty || !current);
            Save.Content = current ? "Сохранить" : folder?.Installed == true ?
                (dirty ? "Обновить и сохранить" : "Обновить мод") :
                (dirty ? "Установить и сохранить" : "Установить мод");
            Notify(folder == null ? "Для установки нужен загрузчик .asi. Закройте игру перед записью." :
                dirty ? "Есть несохранённые изменения. Закройте игру перед записью." :
                !current && folder.Installed ? "Обновление сохранит действующий radio.toml." :
                current ? "Настройки из radio.toml применяются при запуске игры." : "Мод и radio.toml будут записаны в выбранную папку.");
        }

        void Selected(object sender, SelectionChangedEventArgs e) { if (!loading) ShowStation(); }
        void ShowStation()
        {
            int idx = List.SelectedIndex;
            active = idx < 0 ? null : folder.Stations[idx];
            Editor.Visibility = active == null ? Visibility.Collapsed : Visibility.Visible;
            Intro.Visibility = active == null ? Visibility.Visible : Visibility.Collapsed;
            if (active == null)
            {
                IntroTitle.Text = folder == null ? "Соберите своё радио" : "Добавьте первую станцию";
                IntroBody.Text = folder == null ? "Выберите папку mods. Если в ней уже есть radio.toml, станции откроются автоматически." :
                    "Выберите ссылку на эфир, файл потока или папку с MP3. Можно добавить до восьми станций.";
                IntroButton.Content = folder == null ? "Выбрать папку mods" : "＋  Добавить станцию";
                return;
            }
            loading = true;
            EditTitle.Text = "Станция " + (idx + 1).ToString("00");
            Up.IsEnabled = idx > 0;
            Down.IsEnabled = idx + 1 < folder.Stations.Count;
            StationName.Text = active.Name;
            Source.Text = active.Source;
            Volume.Value = active.Volume;
            Meta.IsChecked = active.Metadata;
            (active.Kind == InputKind.Link ? Web : active.Kind == InputKind.File ? LocalFile : Music).IsChecked = true;
            UpdateSource();
            UpdateIcon();
            ShowGain();
            loading = false;
        }

        void UpdateSource()
        {
            Browse.Visibility = active.Kind == InputKind.Link ? Visibility.Collapsed : Visibility.Visible;
            SourceHint.Text = active.Kind == InputKind.Link ? "Прямой адрес HTTP(S), M3U или HLS (.m3u8)" :
                active.Kind == InputKind.File ? "Поток в M3U, M3U8, PLS, STRM, URL, TXT или отдельный MP3, AAC" :
                "MP3 из этой папки будут воспроизводиться по кругу, без подпапок.";
        }

        void UpdateIcon()
        {
            var image = ImageFor(active);
            Preview.Source = image ?? logo;
            ResetIcon.Visibility = image == logo ? Visibility.Collapsed : Visibility.Visible;
            IconHint.Text = image == null ? "Недоступна • встроенная" : image == logo ? "Встроенная" :
                active.Picture != null ? "Новая иконка" : Path.GetFileName(active.Icon);
            IconHint.ToolTip = active.Icon;
        }

        void ShowGain() { Gain.Text = active.Volume.ToString("+0;-0;0") + " дБ"; }

        void Changed(object sender, RoutedEventArgs e)
        {
            if (loading || active == null) return;
            active.Name = StationName.Text;
            active.Source = Source.Text.Trim();
            active.Volume = (int)Volume.Value;
            active.Metadata = Meta.IsChecked == true;
            ShowGain();
            ((Row)List.SelectedItem).Update(active, (BitmapSource)Preview.Source);
            dirty = true;
            ActionState();
        }

        void KindChanged(object sender, RoutedEventArgs e)
        {
            if (loading || active == null) return;
            active.Kind = Web.IsChecked == true ? InputKind.Link : LocalFile.IsChecked == true ? InputKind.File : InputKind.Folder;
            UpdateSource();
            Changed(sender,e);
        }

        void IntroClick(object sender, RoutedEventArgs e)
        {
            if (folder == null) SelectFolder(sender,e);
            else AddClick(sender,e);
        }

        void AddClick(object sender, RoutedEventArgs e)
        {
            if (folder == null || folder.Stations.Count >= RadioConfig.Limit) return;
            folder.Stations.Add(new Station { Name = "Станция " + (folder.Stations.Count + 1) });
            dirty = true;
            Refresh(folder.Stations.Count - 1);
            StationName.Focus();
            StationName.SelectAll();
        }

        void RemoveClick(object sender, RoutedEventArgs e)
        {
            if (MessageBox.Show(this, "Убрать станцию «" + active.Name + "» из списка? Файлы останутся на диске.",
                "Zoomer Radio", MessageBoxButton.YesNo, MessageBoxImage.Question, MessageBoxResult.No) != MessageBoxResult.Yes) return;
            int i = List.SelectedIndex;
            folder.Stations.RemoveAt(i);
            dirty = true;
            Refresh(i);
        }

        void MoveClick(object sender, RoutedEventArgs e)
        {
            int i = List.SelectedIndex, j = i + (sender == Up ? -1 : 1);
            if (i < 0 || j < 0 || j >= folder.Stations.Count) return;
            folder.Stations.RemoveAt(i);
            folder.Stations.Insert(j, active);
            dirty = true;
            Refresh(j);
        }

        void BrowseClick(object sender, RoutedEventArgs e)
        {
            if (active.Kind == InputKind.Folder)
            {
                string path = PickFolder("Папка с файлами MP3", Directory.Exists(Source.Text) ? Source.Text : folder.Root);
                if (path != null) Source.Text = path;
                return;
            }
            var dlg = new OpenFileDialog { Filter = "Файлы потоков и аудио|*.m3u;*.m3u8;*.pls;*.strm;*.url;*.txt;*.mp3;*.aac", DereferenceLinks = false };
            if (dlg.ShowDialog(this) == true) Source.Text = dlg.FileName;
        }

        internal void ChooseArt(byte[] bytes)
        {
            active.Picture = bytes;
            active.Icon = "";
            UpdateIcon();
            Changed(this, new RoutedEventArgs());
        }

        void GalleryClick(object sender, RoutedEventArgs e)
        {
            var gallery = new System.Windows.Controls.Primitives.UniformGrid { Columns = 3, Margin = new Thickness(16) };
            var dialog = Popup("Галерея иконок", gallery);
            dialog.ResizeMode = ResizeMode.NoResize;
            dialog.SizeToContent = SizeToContent.WidthAndHeight;
            for (int i = 0; i < Artwork.Names.Length; i++)
            {
                var png = Artwork.Create(i);
                var tile = new StackPanel();
                var icon = new Image { Source = Installation.Decode(png), Width = 74, Height = 74 };
                RenderOptions.SetBitmapScalingMode(icon, BitmapScalingMode.HighQuality);
                tile.Children.Add(icon);
                tile.Children.Add(new TextBlock { Text = Artwork.Names[i], HorizontalAlignment = HorizontalAlignment.Center,
                    FontWeight = FontWeights.SemiBold, Margin = new Thickness(0,8,0,0) });
                var button = new Button { Content = tile, Height = 134, Width = 124, Margin = new Thickness(5) };
                button.Click += (s, args) => { ChooseArt(png); dialog.DialogResult = true; };
                gallery.Children.Add(button);
            }
            dialog.ShowDialog();
        }

        void PictureClick(object sender, RoutedEventArgs e)
        {
            var dlg = new OpenFileDialog { Filter = "Иконки PNG, JPEG, BMP|*.png;*.jpg;*.jpeg;*.bmp" };
            if (dlg.ShowDialog(this) != true) return;
            try
            {
                ChooseArt(Installation.LoadIcon(dlg.FileName));
            }
            catch (Exception ex) { Problem(ex); }
        }

        void ResetClick(object sender, RoutedEventArgs e)
        {
            active.Picture = null;
            active.Icon = "";
            UpdateIcon();
            Changed(sender,e);
        }

        void SaveClick(object sender, RoutedEventArgs e)
        {
            if (folder == null) return;
            try
            {
                bool install = !current;
                if (install && folder.Installed && MessageBox.Show(this, "Заменить zoomer_radio.asi встроенной версией 0.4.0 beta 1? Предыдущая версия останется в .bak.",
                    "Обновление", MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;
                folder.Apply(install, dirty);
                dirty = false;
                current = true;
                Refresh(List.SelectedIndex);
                Notify((install ? "Мод установлен. " : "Настройки сохранены. ") +
                    (folder.Stations.Count == 0 ? "Добавьте станцию перед запуском игры." : "Станций в radio.toml — " + folder.Stations.Count + ". Перезапустите игру."));
                Status.Foreground = (Brush)FindResource("Mint");
            }
            catch (Exception ex) { Problem(ex); }
        }
    }
}
