using System;
using System.IO;
using System.Diagnostics;
using System.Windows.Forms;
using System.Reflection;
[assembly:AssemblyTitle("happy zapret")]
[assembly:AssemblyVersion("1.1.0.0")]
[assembly:AssemblyFileVersion("1.1.0.0")]
partial class Watch {
 static bool NeedsUpgrade(){
 if(!Installed()||Same(Application.ExecutablePath,helper))return false;
 var current=FileVersionInfo.GetVersionInfo(helper);
 return new Version(current.FileMajorPart,current.FileMinorPart,current.FileBuildPart,current.FilePrivatePart)<typeof(Watch).Assembly.GetName().Version;
 }
 static int Upgrade(){
 try{
 if(!Admin()||!NeedsUpgrade())return 2;
 string stage=helper+"."+Guid.NewGuid().ToString("N");
 File.Copy(Application.ExecutablePath,stage);
 File.Replace(stage,helper,helper+".previous");
 return 0;
 }catch(Exception e){MessageBox.Show(e.Message,"happy zapret");return 1;}
 }
 static bool UpgradeIfNeeded(){
 if(!NeedsUpgrade())return true;
 if(MessageBox.Show("Обновить happy zapret до 1.1? Текущая папка zapret и профиль сохранятся.","happy zapret",MessageBoxButtons.YesNo)!=System.Windows.Forms.DialogResult.Yes)return false;
 if(!LaunchAdmin(Application.ExecutablePath,"/upgrade"))return false;
 if(!File.Exists(tgPath)&&System.Diagnostics.Process.GetProcessesByName("TgWsProxy_windows").Length>0)File.WriteAllText(Path.Combine(home,"legacy-proxy.enabled"),"");
 Shortcut(Environment.SpecialFolder.Desktop,"");Shortcut(Environment.SpecialFolder.Programs,"");
 if(File.Exists(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Startup),"happy zapret.lnk")))Shortcut(Environment.SpecialFolder.Startup,"/startup");
 return true;
 }
}
