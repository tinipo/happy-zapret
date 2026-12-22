using System;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
partial class Watch {
 static BitmapSource[,] gifFrames=new BitmapSource[2,8];
 static BitmapSource Girl(int tick,bool small){
 int index=small?1:0;
 if(gifFrames[index,tick]==null){
 using(var stream=typeof(Watch).Assembly.GetManifestResourceStream("animation"))
 using(var gif=System.Drawing.Image.FromStream(stream)){
 int w=gif.Width,h=gif.Height;
 for(int f=0;f<8;f++){
 gif.SelectActiveFrame(FrameDimension.Time,f);
 using(var src=new Bitmap(w,h,System.Drawing.Imaging.PixelFormat.Format32bppArgb)){
 using(var g=Graphics.FromImage(src)){g.Clear(System.Drawing.Color.White);g.DrawImageUnscaled(gif,0,0);}
 var bits=src.LockBits(new Rectangle(0,0,w,h),ImageLockMode.ReadOnly,src.PixelFormat);
 int[] rgb=new int[w*h];Marshal.Copy(bits.Scan0,rgb,0,rgb.Length);src.UnlockBits(bits);
 int height=small?88:176,width=small?106:211;
 var pixels=new byte[height*width*4];
 for(int y=0;y<height;y++)for(int x=0;x<width;x++){
 int peak=0,sum=0,count=0;
 for(int j=y*h/height;j<(y+1)*h/height;j++)
 for(int i=x*w/width;i<(x+1)*w/width;i++){
 int ink=i<48?0:255-(rgb[j*w+i]&255);peak=Math.Max(peak,ink);sum+=ink;count++;
 }
 byte a=(byte)Math.Min(255,(small?.87:.60)*peak+1.4*sum/count);
 int p=4*(y*width+x);pixels[p]=pixels[p+1]=pixels[p+2]=pixels[p+3]=a;
 }
 // Keep the text strokes but drop distant isolated specks.
 int radius=small?4:6;
 for(int y=0;y<height;y++)for(int x=0;x<width;x++){
 int k=4*(y*width+x);if(pixels[k]==0)continue;
 int nearby=0;
 for(int j=Math.Max(0,y-radius);j<=Math.Min(height-1,y+radius)&&nearby<4;j++)
 for(int i=Math.Max(0,x-radius);i<=Math.Min(width-1,x+radius);i++)if(pixels[4*(j*width+i)]!=0)nearby++;
 if(nearby<4)Array.Clear(pixels,k,4);
 }
 var frame=BitmapSource.Create(width,height,96,96,PixelFormats.Pbgra32,null,pixels,width*4);
 frame.Freeze();gifFrames[index,f]=frame;
 }
 }
 }}
 return gifFrames[index,tick];
 }
}



