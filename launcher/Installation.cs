using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Windows;
using System.Windows.Media.Imaging;

namespace ZoomerRadio
{
    internal sealed class Installation
    {
        public readonly string Root;
        public List<Station> Stations { get; private set; }
        public string Config => Path.Combine(Root, "radio.toml");
        public string Mod => Path.Combine(Root, "zoomer_radio.asi");
        public bool Installed => File.Exists(Mod);
        public bool Current => Installed && Matches(Mod, Payload.Value);
        static readonly Lazy<byte[]> Payload = new Lazy<byte[]>(() => Resource("zoomer_radio.asi"));
        byte[] original;

        public Installation(string path)
        {
            Root = Path.GetFullPath(path);
            if (!Directory.Exists(Root)) throw new DirectoryNotFoundException("Выберите существующую папку mods.");
            original = Snapshot();
            Stations = original == null ? new List<Station>() : RadioConfig.Parse(RadioConfig.Utf8.GetString(original), Root);
        }

        public static byte[] Resource(string name)
        {
            using (var stream = typeof(Installation).Assembly.GetManifestResourceStream(name))
            using (var output = new MemoryStream())
            {
                if (stream == null) throw new InvalidDataException("В сборке отсутствует " + name);
                stream.CopyTo(output);
                return output.ToArray();
            }
        }

        static bool Matches(string path, byte[] bytes) =>
            new FileInfo(path).Length == bytes.Length && File.ReadAllBytes(path).SequenceEqual(bytes);

        byte[] Snapshot() => File.Exists(Config) ? RadioConfig.ReadSmallFile(Config, 1048576) : null;

        void EnsureUnchanged()
        {
            var current = Snapshot();
            if ((current == null) != (original == null) || (current != null && !current.SequenceEqual(original)))
                throw new IOException("radio.toml изменился на диске. Откройте папку заново, чтобы загрузить изменения.");
        }

        // Decode now, so deleting or changing the original can't invalidate a pending edit.
        public static BitmapSource Decode(byte[] data)
        {
            using (var stream = new MemoryStream(data))
            {
                var decoder = BitmapDecoder.Create(stream, BitmapCreateOptions.PreservePixelFormat, BitmapCacheOption.None);
                var frame = decoder.Frames[0];
                int w = frame.PixelWidth, h = frame.PixelHeight;
                if (!(decoder is PngBitmapDecoder || decoder is JpegBitmapDecoder || decoder is BmpBitmapDecoder)
                    || w > 8192 || h > 8192 || Math.Max(w,h) > 4 * Math.Min(w,h))
                    throw new InvalidDataException("Выберите PNG, JPG или BMP до 8192 пикселей со сторонами в пределах 4:1.");
                var img = new BitmapImage();
                img.BeginInit();
                stream.Position = 0;
                img.StreamSource = stream;
                img.CacheOption = BitmapCacheOption.OnLoad;
                if (w < h) img.DecodePixelWidth = Math.Min(256,w);
                else img.DecodePixelHeight = Math.Min(256,h);
                img.EndInit();
                int side = Math.Min(img.PixelWidth, img.PixelHeight);
                var square = new CroppedBitmap(img, new Int32Rect((img.PixelWidth - side) / 2, (img.PixelHeight - side) / 2, side, side));
                square.Freeze();
                return square;
            }
        }

        public static byte[] LoadIcon(string path)
        {
            var image = Decode(RadioConfig.ReadSmallFile(path, 16 * 1024 * 1024));
            var png = new PngBitmapEncoder();
            png.Frames.Add(BitmapFrame.Create(image));
            using (var output = new MemoryStream())
            {
                png.Save(output);
                return output.ToArray();
            }
        }

        static string IconName(byte[] bytes)
        {
            using (var sha = SHA256.Create())
                return "ZoomerRadio/icons/" + BitConverter.ToString(sha.ComputeHash(bytes)).Replace("-", "").ToLowerInvariant().Substring(0, 24) + ".png";
        }

        // Stage each write on the destination volume. Keep the previous ASI and
        // TOML on success. Never overwrite unrelated files or a previous backup.
        sealed class Change
        {
            public string Path, Backup;
            public void Revert()
            {
                if (Backup == null) File.Delete(Path);
                else File.Replace(Backup, Path, null);
            }
        }

        static void Put(string path, byte[] bytes, Stack<Change> changes, bool replace)
        {
            bool exists = File.Exists(path);
            if (exists && Matches(path, bytes)) return;
            if (exists && !replace) throw new IOException("Файл иконки с таким именем уже существует и отличается.");
            string token = Guid.NewGuid().ToString("N");
            string tmp = Path.Combine(Path.GetDirectoryName(path), token.Substring(0, 16) + ".tmp");
            string backup = exists ? path + "." + DateTime.Now.ToString("yyyyMMdd-HHmmss") + "-" + token.Substring(0, 6) + ".bak" : null;
            try
            {
                using (var f = new FileStream(tmp, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                {
                    f.Write(bytes, 0, bytes.Length);
                    f.Flush(true);
                }
                if (exists) File.Replace(tmp, path, backup);
                else File.Move(tmp, path);
                changes.Push(new Change { Path = path, Backup = backup });
            }
            finally { if (File.Exists(tmp)) File.Delete(tmp); }
        }

        public void Apply(bool install, bool save)
        {
            if (!Directory.Exists(Root)) throw new DirectoryNotFoundException(Root);
            if (!install && !Installed) throw new IOException("Сначала установите мод.");
            if (install && File.Exists(Path.Combine(Root, "vi_radio.asi")))
                throw new IOException("В папке уже есть vi_radio.asi. Переместите старый мод за пределы папки загрузчика.");
            if (Stations.Count > RadioConfig.Limit) throw new InvalidDataException("Максимум 8 станций.");
            var next = Stations.Select(s => s.Copy()).ToList();
            var images = new Dictionary<string,byte[]>();
            if (save)
            {
                for (int i = 0; i < next.Count; i++)
                {
                    var item = next[i];
                    try { RadioConfig.Validate(item, Root, true); }
                    catch (Exception ex) { throw new InvalidDataException("Станция " + (i + 1) + ". " + ex.Message, ex); }
                    if (item.Picture == null) continue;
                    item.Icon = IconName(item.Picture);
                    images[item.Icon] = item.Picture;
                    item.Picture = null;
                }
            }
            var output = save || original == null ? RadioConfig.Utf8.GetBytes(RadioConfig.Serialize(next)) : original;
            if (output.Length > 1048576) throw new InvalidDataException("Конфигурация больше 1 МБ.");
            var changes = new Stack<Change>();
            try
            {
                EnsureUnchanged();
                foreach (var image in images)
                {
                    var path = RadioConfig.FullPath(Root, image.Key);
                    Directory.CreateDirectory(Path.GetDirectoryName(path));
                    Put(path, image.Value, changes, false);
                }
                if (install) Put(Mod, Payload.Value, changes, true);
                EnsureUnchanged();
                if (save || original == null) Put(Config, output, changes, true);
            }
            catch (Exception error)
            {
                var failed = new List<string>();
                foreach (var change in changes)
                {
                    try { change.Revert(); }
                    catch { failed.Add(change.Backup ?? change.Path); }
                }
                if (failed.Count > 0) throw new IOException("Проверьте файлы после ошибки записи.\n" + string.Join("\n", failed), error);
                throw;
            }
            original = output;
            if (save) Stations = next;
        }
    }
}
