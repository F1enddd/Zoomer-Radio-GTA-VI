using System;
using System.IO;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace ZoomerRadio
{
    internal static class Artwork
    {
        internal static readonly string[] Names = { "Закат", "Пульс", "Винил", "Кассета", "Молния", "Эфир" };
        static Color ColorOf(string hex) => (Color)ColorConverter.ConvertFromString("#" + hex);
        static Brush Paint(string hex) => new SolidColorBrush(ColorOf(hex));

        internal static byte[] Create(int index)
        {
            var visual = new DrawingVisual();
            var center = new Point(128, 128);
            var night = Paint("18152C");
            var ivory = Paint("FFF4DB");
            var mint = Paint("78FFDD");
            var pink = Paint("FF598D");
            var sun = new LinearGradientBrush(ColorOf("FFDA70"),ColorOf("FF357C"), 90);
            var ocean = new LinearGradientBrush(ColorOf("77FFE4"),ColorOf("4372FF"), 65);
            var sky = new LinearGradientBrush(ColorOf("AD86FF"),ColorOf("6331CD"), 95);
            using (var d = visual.RenderOpen())
            {
                Brush bg = new Brush[] { night, ocean, pink, sky, sun, night }[index];
                d.DrawEllipse(bg, null, center, 127, 127);
                switch (index)
                {
                    case 0:
                        d.DrawEllipse(sun, null, center, 94, 94);
                        for (int i = 0; i < 6; i++)
                            d.DrawRectangle(night, null, new Rect(30, 104 + i * 19, 196, 4 + i * 2));
                        break;
                    case 1:
                        int[] bars = { 34, 88, 136, 68, 166, 100, 46 };
                        for (int i = 0; i < bars.Length; i++)
                            d.DrawRoundedRectangle(night, null, new Rect(44 + 25 * i, 128 - bars[i] / 2, 18, bars[i]), 9, 9);
                        break;
                    case 2:
                        d.DrawEllipse(night,null,center,103,103);
                        d.DrawEllipse(ivory,null,center,46,46);
                        d.DrawEllipse(night,null,center,13,13);
                        d.DrawGeometry(null, new Pen(ivory, 8), Geometry.Parse("M48,128 A80,80 0 0 1 128,48 M208,128 A80,80 0 0 1 128,208"));
                        break;
                    case 3:
                        d.DrawRoundedRectangle(ivory,null,new Rect(28,62,200,132),17,17);
                        d.DrawRoundedRectangle(night,null,new Rect(45,83,166,68),34,34);
                        foreach (int x in new[] { 81,175 })
                        {
                            d.DrawEllipse(mint,null,new Point(x,117),21,21);
                            d.DrawEllipse(night,null,new Point(x,117),9,9);
                        }
                        d.DrawGeometry(night,null,Geometry.Parse("M63,195 L76,166 180,166 193,195 Z"));
                        break;
                    case 4:
                        d.DrawGeometry(night,null,Geometry.Parse("M144,26 L52,144 114,144 96,231 204,102 141,102 169,26 Z"));
                        break;
                    default:
                        d.DrawEllipse(pink,null,center,25,25);
                        for (int r = 55; r < 100; r += 36)
                        {
                            int dx = (int)(r * .7);
                            foreach (int sign in new[] { -1, 1 })
                            {
                                var figure = new PathFigure { StartPoint = new Point(128 + sign * dx, 128 - dx) };
                                figure.Segments.Add(new ArcSegment(new Point(128 + sign * dx, 128 + dx), new Size(r, r), 0, false,
                                    sign > 0 ? SweepDirection.Clockwise : SweepDirection.Counterclockwise, true));
                                d.DrawGeometry(null, new Pen(mint,18) { StartLineCap = PenLineCap.Round, EndLineCap = PenLineCap.Round },
                                    new PathGeometry(new[] { figure }));
                            }
                        }
                        break;
                }
            }
            var bitmap = new RenderTargetBitmap(256,256,96,96,PixelFormats.Pbgra32);
            bitmap.Render(visual);
            var encoder = new PngBitmapEncoder();
            encoder.Frames.Add(BitmapFrame.Create(bitmap));
            using (var output = new MemoryStream())
            {
                encoder.Save(output);
                return output.ToArray();
            }
        }
    }
}
