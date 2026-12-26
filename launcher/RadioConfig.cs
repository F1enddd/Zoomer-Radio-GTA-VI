using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace ZoomerRadio
{
    internal enum InputKind { Link, File, Folder }

    internal sealed class Station
    {
        public string Name = "", Source = "", Icon = "";
        public int Volume = -5;
        public bool Metadata = true, Continuous;
        public InputKind Kind;
        public byte[] Picture;
        public Station Copy() => (Station)MemberwiseClone();
    }

    // The launcher edits the documented, one-key-per-line subset. Refuse any
    // unfamiliar syntax before writing, so a manual config can't lose fields.
    internal static class RadioConfig
    {
        public const int Limit = 8;
        public static readonly UTF8Encoding Utf8 = new UTF8Encoding(false, true);
        static readonly string[] Descriptors = { ".m3u", ".m3u8", ".pls", ".strm", ".url", ".txt" };
        static readonly string[] Audio = { ".mp3", ".aac" };

        public static string FullPath(string root, string value) =>
            Path.GetFullPath(Path.Combine(root, value));

        public static bool IsWeb(string s) =>
            s.StartsWith("https://", StringComparison.OrdinalIgnoreCase) ||
            s.StartsWith("http://", StringComparison.OrdinalIgnoreCase);

        public static bool IsLink(string s) =>
            IsWeb(s) && !s.Any(char.IsWhiteSpace) && !s.Contains("\\") &&
            Uri.TryCreate(s, UriKind.Absolute, out var u) && u.Host.Length > 0 && u.UserInfo.Length == 0;

        public static string StreamLink(string path)
        {
            string first = null;
            foreach (string raw in ReadText(path).Split('\n'))
            {
                string line = raw.Trim();
                if (line.StartsWith("#EXT-X-TARGETDURATION") || line.StartsWith("#EXT-X-MEDIA-SEQUENCE"))
                    throw new InvalidDataException("Для HLS укажите ссылку на удалённый .m3u8.");
                string value = Regex.Replace(line, @"^(?:File[0-9]+|URL)\s*=\s*", "", RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
                if (first == null && IsLink(value)) first = value;
            }
            return first ?? throw new InvalidDataException("В файле нет адреса потока HTTP или HTTPS.");
        }

        public static string ReadText(string path)
        {
            var bytes = ReadSmallFile(path, 1024 * 1024);
            return Utf8.GetString(bytes).TrimStart('\uFEFF');
        }

        public static byte[] ReadSmallFile(string path, int max)
        {
            using (var file = File.OpenRead(path))
            {
                if (file.Length > max) throw new InvalidDataException("Файл слишком большой. Лимит " + max / 1048576 + " МБ.");
                var data = new byte[(int)file.Length];
                for (int pos = 0; pos < data.Length;)
                {
                    int n = file.Read(data, pos, data.Length - pos);
                    if (n == 0) throw new EndOfStreamException();
                    pos += n;
                }
                return data;
            }
        }

        static InputKind Detect(string root, string source)
        {
            if (IsWeb(source)) return InputKind.Link;
            var path = FullPath(root, source);
            if (Directory.Exists(path)) return InputKind.Folder;
            var ext = Path.GetExtension(path).ToLowerInvariant();
            return Audio.Contains(ext) || Descriptors.Contains(ext) || File.Exists(path) ? InputKind.File : InputKind.Folder;
        }

        public static void Validate(Station st, string root, bool checkFiles)
        {
            if (string.IsNullOrWhiteSpace(st.Name) || Utf8.GetByteCount(st.Name) > 255 || st.Name.Any(char.IsControl))
                throw new InvalidDataException("Укажите название до 255 байт в UTF-8.");
            if (string.IsNullOrWhiteSpace(st.Source) || st.Source.Any(char.IsControl))
                throw new InvalidDataException("Укажите источник звука.");
            if (st.Volume < -20 || st.Volume > 10)
                throw new InvalidDataException("Громкость должна быть от −20 до +10 дБ.");
            if (st.Icon.Any(char.IsControl)) throw new InvalidDataException("Недопустимый путь к иконке.");
            if (st.Kind == InputKind.Link)
            {
                if (!IsLink(st.Source)) throw new InvalidDataException("Укажите ссылку HTTP или HTTPS без пробелов и логина.");
                return;
            }
            if (st.Source.Contains("://")) throw new InvalidDataException("Для адреса эфира выберите «Ссылка».");
            if (!checkFiles) return;
            string path = FullPath(root, st.Source);
            if (st.Kind == InputKind.Folder)
            {
                if (!Directory.Exists(path)) throw new InvalidDataException("Папка с MP3 не найдена.");
                if (!Directory.EnumerateFiles(path).Any(f => Path.GetExtension(f).Equals(".mp3", StringComparison.OrdinalIgnoreCase)))
                    throw new InvalidDataException("В папке нет MP3. Вложенные папки не сканируются.");
            }
            else
            {
                if (!File.Exists(path)) throw new InvalidDataException("Файл источника не найден.");
                string ext = Path.GetExtension(path).ToLowerInvariant();
                if (Descriptors.Contains(ext)) StreamLink(path);
                else if (!Audio.Contains(ext)) throw new InvalidDataException("Выберите M3U, M3U8, PLS, STRM, URL, TXT, MP3 или AAC.");
            }
        }

        static string ReadString(string s)
        {
            if (s.Length < 2 || (s[0] != '\'' && s[0] != '"')) throw new FormatException("Нужна строка в кавычках.");
            var text = new StringBuilder();
            for (int i = 1; i < s.Length; i++)
            {
                char c = s[i];
                if (c == s[0])
                {
                    string tail = s.Substring(i + 1).TrimStart();
                    if (tail.Length == 0 || tail.StartsWith("#")) return text.ToString();
                    throw new FormatException("Лишний текст после строки.");
                }
                if (c == '\\' && s[0] == '"')
                {
                    if (++i >= s.Length) break;
                    c = s[i];
                    if (c == 'u' || c == 'U')
                    {
                        int n = c == 'u' ? 4 : 8;
                        text.Append(char.ConvertFromUtf32(int.Parse(s.Substring(i + 1, n), NumberStyles.HexNumber, CultureInfo.InvariantCulture)));
                        i += n;
                        continue;
                    }
                    if (c != '\\' && c != '"') throw new FormatException("Для пути Windows используйте одинарные кавычки.");
                }
                text.Append(c);
            }
            throw new FormatException("Закройте кавычки.");
        }

        sealed class Entry
        {
            public Station Item = new Station();
            public HashSet<string> Fields = new HashSet<string>();
            public List<Station> Streams = new List<Station>();
            public int Selected;
        }

        public static List<Station> Parse(string text, string root)
        {
            var groups = new List<Entry>();
            Entry group = null;
            Station stream = null;
            var streamFields = new HashSet<string>();
            bool flat = false, empty = false;
            int number = 0;
            foreach (var raw in text.TrimStart('\uFEFF').Split('\n'))
            {
                number++;
                var line = raw.Trim();
                if (line.Length == 0 || line.StartsWith("#")) continue;
                try
                {
                    string header = line.Split('#')[0].Trim();
                    if (empty) throw new FormatException("Лишние данные после пустого списка.");
                    if (header == "[[stations]]" && !flat)
                    {
                        groups.Add(group = new Entry());
                        stream = null;
                        continue;
                    }
                    if (group == null)
                    {
                        if (Regex.IsMatch(header, @"^stations\s*=\s*\[\s*\]$")) { empty = true; continue; }
                        flat = true;
                        groups.Add(group = new Entry());
                    }
                    if (header == (flat ? "[[streams]]" : "[[stations.streams]]"))
                    {
                        group.Streams.Add(stream = new Station());
                        streamFields.Clear();
                        continue;
                    }
                    int at = line.IndexOf('=');
                    if (at < 1) throw new FormatException("Ожидается [[stations]] или ключ = значение.");
                    string key = line.Substring(0, at).Trim();
                    if (key == "icon_path" || key == "cover") key = "icon";
                    string value = line.Substring(at + 1).Trim();
                    string scalar = value.Split('#')[0].Trim();
                    if (!(stream == null ? group.Fields : streamFields).Add(key))
                        throw new FormatException("Повторяется поле " + key + ".");
                    if (stream != null)
                    {
                        if (key == "name") stream.Name = ReadString(value);
                        else if (key == "url") stream.Source = ReadString(value);
                        else throw new FormatException("Неизвестный параметр потока.");
                        continue;
                    }
                    switch (key)
                    {
                        case "name": group.Item.Name = ReadString(value); break;
                        case "source": group.Item.Source = ReadString(value); break;
                        case "icon": group.Item.Icon = ReadString(value); break;
                        case "volume_db": group.Item.Volume = int.Parse(scalar, CultureInfo.InvariantCulture); break;
                        case "selected": group.Selected = int.Parse(scalar, CultureInfo.InvariantCulture); break;
                        case "show_metadata": group.Item.Metadata = Bool(scalar); break;
                        case "continuous_playback": group.Item.Continuous = Bool(scalar); break;
                        default: throw new FormatException("Неизвестный параметр " + key + ".");
                    }
                }
                catch (Exception ex) { throw new InvalidDataException("radio.toml, строка " + number + ". " + ex.Message, ex); }
            }

            var result = new List<Station>();
            foreach (var g in groups)
            {
                if (g.Streams.Count == 0)
                {
                    if (g.Fields.Contains("selected")) throw new InvalidDataException("Отсутствует список потоков.");
                    g.Item.Kind = Detect(root, g.Item.Source);
                    result.Add(g.Item);
                }
                else
                {
                    if (g.Fields.Contains("source") || g.Selected < 0 || g.Selected >= g.Streams.Count)
                        throw new InvalidDataException("Проверьте selected и список потоков.");
                    foreach (var s in g.Streams.OrderByDescending(x => x == g.Streams[g.Selected]))
                    {
                        var item = g.Item.Copy();
                        if (g.Streams.Count > 1 && s.Name.Length > 0) item.Name = s.Name;
                        if (item.Name.Length == 0) item.Name = "Zoomer Radio";
                        item.Source = s.Source;
                        result.Add(item);
                    }
                }
            }
            if (result.Count > Limit) throw new InvalidDataException("В конфигурации больше восьми станций.");
            foreach (var item in result) Validate(item, root, false);
            return result;
        }

        static bool Bool(string s) => s == "true" ? true : s == "false" ? false : throw new FormatException("Укажите true или false.");
        static string Quote(string s) => !s.Contains("'") ? "'" + s + "'" : "\"" + s.Replace("\\", "\\\\").Replace("\"", "\\\"") + "\"";

        public static string Serialize(List<Station> stations)
        {
            if (stations.Count > Limit) throw new InvalidDataException("Допустимо не больше восьми станций.");
            if (stations.Count == 0) return "stations = []\r\n";
            var b = new StringBuilder("# Zoomer Radio • UTF-8\r\n");
            foreach (var st in stations)
            {
                b.AppendLine().AppendLine("[[stations]]");
                b.AppendLine("name = " + Quote(st.Name));
                b.AppendLine("source = " + Quote(st.Source));
                if (st.Icon.Length > 0) b.AppendLine("icon = " + Quote(st.Icon));
                b.AppendLine("volume_db = " + st.Volume.ToString(CultureInfo.InvariantCulture));
                b.AppendLine("show_metadata = " + (st.Metadata ? "true" : "false"));
                if (st.Continuous) b.AppendLine("continuous_playback = true");
            }
            return b.ToString();
        }
    }
}
