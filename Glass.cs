using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using Microsoft.Win32;

partial class Watch {
 static string GlassPath {get{return Path.Combine(home,"glass.txt");}}
 static int ReadGlass(){
    try{int n=int.Parse(File.ReadAllText(GlassPath));if(n>=0&&n<=2)return n;}catch{}
    try{if((int)Registry.GetValue(@"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize","EnableTransparency",1)==0)return 1;}catch{}
    return 0;
 }
 static int glassMode=ReadGlass();
 Button glassButton;
 static string GlassLabel(){return new[]{"Фон · блюр","Фон · стекло","Фон · тёмный"}[glassMode];}
 void ToggleGlass(){
    glassMode=(glassMode+1)%3;
    try{File.WriteAllText(GlassPath,glassMode.ToString());}catch(Exception e){detail.Text=e.Message;}
    foreach(Window w in app.Windows){
        var box=w.Content as Viewbox;
        if(box!=null&&box.Child is Canvas&&new WindowInteropHelper(w).Handle!=IntPtr.Zero)
            Backdrop(w,(Canvas)box.Child);
    }
    glassButton.Content=GlassLabel();
 }
 static void Backdrop(Window w,Canvas c){
    bool blur=glassMode==0&&!SystemParameters.HighContrast;
    var a=new Accent{State=blur?3:0};
    var t=new Attr{Key=19,Size=Marshal.SizeOf(a)};
    t.Ptr=Marshal.AllocHGlobal(t.Size);
    try{
        Marshal.StructureToPtr(a,t.Ptr,false);
        if(SetWindowCompositionAttribute(new WindowInteropHelper(w).Handle,ref t)==0)blur=false;
    }catch{blur=false;}finally{Marshal.FreeHGlobal(t.Ptr);}
    byte alpha=(byte)(SystemParameters.HighContrast?255:glassMode==2?224:blur?104:132);
    c.Background=new SolidColorBrush(Color.FromArgb(alpha,0,0,0));
 }
}
