using System;
using System.IO;
using System.Linq;

partial class Watch {
 static void Assert(bool condition,string label){
 if(!condition)throw new Exception(label);
 Console.WriteLine("OK  "+label);
 }
 public static void Validate(){
 string temp=Path.Combine(Path.GetTempPath(),"happy-"+Guid.NewGuid().ToString("N"));
 Directory.CreateDirectory(temp);
 try{
 Assert(TagVersion("v1.3")==new Version(1,3,0,0)&&TagVersion("v1.10")>TagVersion("v1.9.9")&&TagVersion("v2.0-rc")==null&&TagVersion("v1.3 /x")==null,"stable numeric versions only");
 Assert(ValidDigest(new string('f',64))&&!ValidDigest(new string('g',64))&&!ValidDigest(new string('f',63)),"strict SHA-256 format");
 string folder=Path.Combine(temp,@"zapret-3\zapret-3");
 foreach(var dir in new[]{"bin","lists","lua","utils"})Directory.CreateDirectory(Path.Combine(folder,dir));
 foreach(var file in new[]{"service.bat",@"bin\winws2.exe",@"bin\WinDivert.dll",@"lists\my-user.txt",@"utils\game_filter.enabled","unrelated.txt"})
 File.WriteAllText(Path.Combine(folder,file),"fixture");
 Assert(!ValidFolder(folder),"reject missing profiles");
 File.WriteAllText(Path.Combine(folder,"general (ALT5).bat"),"fixture");
 Assert(ValidFolder(folder)&&Same(folder,Normalize(Path.Combine(folder,"bin"))),"bin selection");
 Assert(Discover(new[]{temp,folder,folder.ToUpperInvariant()}).Length==1,"nested discovery and deduplication");
 string second=Path.Combine(temp,"Моя сборка");
 CopyLocal(folder,second);
 Assert(ValidFolder(second)&&File.Exists(Path.Combine(second,@"lists\my-user.txt"))&&File.Exists(Path.Combine(second,@"utils\game_filter.enabled")),"import into Unicode path");
 Assert(!File.Exists(Path.Combine(second,"unrelated.txt")),"skip unrelated files");
 Assert(Discover(new[]{second,temp}).Length==2,"multiple candidates");
 Assert(ProfileOrDefault(second,"general (ALT11)")=="general (ALT5)","fallback profile");
 Assert(Plan(false,false,false)=="Установить"&&Plan(true,false,false)=="Восстановить"&&Plan(true,true,true)=="Обновить"&&Plan(true,true,false)=="Восстановить","install, orphan, upgrade, repair");
 vault=Path.Combine(temp,"old-app");
 Directory.CreateDirectory(vault);
 var prior=Path.Combine(vault,"active.txt");
 File.WriteAllText(prior,"keep me");
 var copy=StageCopy(second,null);
 Assert(ValidFolder(copy)&&File.ReadAllText(prior)=="keep me"&&ValidFolder(second),"recover without touching older files");
 Assert(StageCopy("/keep",copy)==copy&&Directory.GetDirectories(vault).Length==1,"reuse valid working copy");
 File.Delete(Path.Combine(second,@"bin\winws2.exe"));
 Assert(!ValidFolder(second),"reject broken binary layout");
 DeployTray();DeployTray();
 Assert(File.ReadAllBytes(TrayPath).SequenceEqual(File.ReadAllBytes(Path.Combine(AppDomain.CurrentDomain.BaseDirectory,"happy-tray.exe"))),"embedded Rust tray install and replace");
 bool refused=false;
 try{VerifySetup(TrayPath,new string('0',64));}catch(Exception err){refused=err.Message.Contains("SHA-256");}
 Assert(refused,"reject modified installer");
 int[] a={150,160,170}, b={100,100,100}, good={48,50,52}, spikes={10,50,99}, down={-1,-1,-1}, bad={50,-1,50};
 Assert(Jitter(good)==2&&Jitter(bad)==-1&&Score(a,b,good)==366&&Score(a,b,spikes)>Score(a,b,good)&&Score(a,b,bad)<Score(a,b,down)&&Score(a,bad,good)==-1,"ranking");
 }finally{Directory.Delete(temp,true);}
 }
}
class Tests{
 [STAThread] public static int Main(){
 try{Watch.Validate();return 0;}catch(Exception e){Console.WriteLine(e);return 1;}
 }
}
