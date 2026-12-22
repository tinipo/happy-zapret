using System;
using System.IO;
using System.Diagnostics;
using System.Linq;
using System.Runtime.InteropServices;
using System.Windows;
using Path=System.IO.Path;

partial class Watch {
 static string TrayPath {get{return Path.Combine(vault,"happy-tray.exe");}}
 [DllImport("user32.dll",CharSet=CharSet.Unicode)]
 static extern IntPtr FindWindow(string cls,string title);
 [DllImport("user32.dll")]
 static extern bool PostMessage(IntPtr hwnd,int message,IntPtr wp,IntPtr lp);
 [DllImport("user32.dll")]
 static extern uint GetWindowThreadProcessId(IntPtr hwnd,out int pid);
 static bool StopIdle(){
    var hwnd=FindWindow("HappyZapret.Idle",null);
    if(hwnd==IntPtr.Zero)return false;
    int id;GetWindowThreadProcessId(hwnd,out id);
    try{
        using(var p=Process.GetProcessById(id)){
            if(!Same(p.MainModule.FileName,TrayPath))return false;
            PostMessage(hwnd,16,IntPtr.Zero,IntPtr.Zero);
            return p.WaitForExit(1500);
        }
    }catch{return false;}
 }
 static void DeployTray(){
    var temp=TrayPath+"."+Guid.NewGuid().ToString("N");
    try{
        using(var input=typeof(Watch).Assembly.GetManifestResourceStream("tray"))
        using(var output=new FileStream(temp,FileMode.CreateNew,FileAccess.Write))input.CopyTo(output);
        if(File.Exists(TrayPath))File.Replace(temp,TrayPath,null);
        else File.Move(temp,TrayPath);
    }finally{if(File.Exists(temp))File.Delete(temp);}
 }
 bool starting,restoring,idleFailed;
 int idleTicks;
 void AnimationState(){
    if(pop.IsVisible||(IsVisible&&WindowState!=WindowState.Minimized)){Frame();anim.Start();}
    else anim.Stop();
 }
 void IdleTick(){
    if(exit||starting||waiting||busy||idleFailed||app.Windows.Cast<Window>().Any(w=>w.IsVisible)){
        idleTicks=0;return;
    }
    if(++idleTicks<6)return;
    idleFailed=true;
    try{
        using(var child=Process.Start(new ProcessStartInfo(TrayPath){WorkingDirectory=vault,UseShellExecute=false})){
            if(!child.WaitForInputIdle(2000)||child.HasExited)return;
            int id;GetWindowThreadProcessId(FindWindow("HappyZapret.Idle",null),out id);
            if(id!=child.Id)return;
            if(show.WaitOne(0)){StopIdle();idleFailed=false;OpenWindow();return;}
            exit=true;tray.Visible=false;app.Shutdown();
        }
    }catch(Exception e){Trace.WriteLine(e);}
 }
 static string LastMeasurement {get{return Path.Combine(home,"last-measurement.txt");}}
 bool RestoreLast(){
    try{
        var file=LastMeasurement;
        var rows=File.ReadAllLines(file);
        if(rows.Length!=3||!Same(rows[0],root)||!rows[2].StartsWith(Short(alt)+"|"))return false;
        restoring=true;
        Paint("Последний замер · "+rows[1],100,rows[2]);
        when.Text="Медиана HTTPS   /   "+File.GetLastWriteTime(file).ToString("dd.MM HH:mm");
        tgLocal=ReadTgVersion();tgUpgrade="последняя проверка";
        var cache=Path.Combine(home,"telegram-status.txt");
        tgResult=File.Exists(cache)?File.ReadAllText(cache):"Нет замера";
        TgView();return true;
    }catch{return false;}finally{restoring=false;}
 }
}
