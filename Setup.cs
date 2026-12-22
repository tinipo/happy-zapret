using System;
using System.IO;
using System.Diagnostics;
using System.Linq;
using System.Threading;
using System.Security.Principal;
using System.Security.Cryptography;
using System.Windows.Forms;
partial class Watch {
 static string vault=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),"happy zapret");
 static string helper=Path.Combine(vault,"happy zapret.exe");
 static string ready=Path.Combine(vault,"ready");
 static bool fixedMode;
 static string Sid(){return WindowsIdentity.GetCurrent().User.Value;}
 static bool Installed(){return File.Exists(ready)&&File.ReadAllText(ready)==Sid();}
 static dynamic Scheduler(){
 dynamic svc=Activator.CreateInstance(Type.GetTypeFromProgID("Schedule.Service"));svc.Connect();return svc;
 }
 static string NameFor(string job){return "happy zapret - "+job+" - "+Sid();}
 static void Register(string job){
 dynamic service=Scheduler(),folder=service.GetFolder("\\"),task=service.NewTask(0);
 task.RegistrationInfo.Description="happy zapret / "+job;
 task.Principal.UserId=Sid();task.Principal.LogonType=3;task.Principal.RunLevel=1;
 task.Settings.DisallowStartIfOnBatteries=false;task.Settings.StopIfGoingOnBatteries=false;
 task.Settings.AllowDemandStart=true;task.Settings.ExecutionTimeLimit="PT20M";
 dynamic act=task.Actions.Create(0);act.Path=helper;act.WorkingDirectory=vault;act.Arguments="/fixed "+job;
 if(testing){Console.WriteLine(task.XmlText);return;} folder.RegisterTaskDefinition(NameFor(job),task,6,Sid(),null,3,"D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;"+Sid()+")");
 }

 static int Install(string source){
 bool created=false;
 try{
 if(!Admin())return 2;
 if(Installed())return 0;
 if(Directory.Exists(vault))throw new Exception("Папка уже существует: "+vault);
 if(source!=null&&!Trust(source))return 1;
 Directory.CreateDirectory(vault);created=true;
 File.Copy(Application.ExecutablePath,helper);
 if(source!=null)CopyLocal(source,vault+@"\zapret");else CopyFiles(vault+@"\zapret");
 string name=ProfileOrDefault(vault+@"\zapret",alt);
 File.WriteAllLines(vault+@"\active.txt",new[]{vault+@"\zapret",name});
 Register("check");Register("scan");
 File.WriteAllText(ready,Sid());return 0;
  }catch(Exception e){
 if(created&&!File.Exists(ready)){
 try{Directory.Move(vault,vault+".incomplete-"+Guid.NewGuid().ToString("N"));}catch(IOException){}
 }
 MessageBox.Show(e.Message,"happy zapret");return 1;
 }
 }
 static bool SetupOnce(string source){
 return LaunchAdmin(Application.ExecutablePath,source==null?"/setup":"/setup \""+source+"\"")&&Installed();
 }
 static void ProtectedState(){
 string[] lines=File.ReadAllLines(vault+@"\active.txt");
 root=lines[0];alt=lines[1];
 if(!Path.GetFullPath(root).StartsWith(vault+@"\",StringComparison.OrdinalIgnoreCase)||!Choices().Contains(alt))throw new Exception("Проверьте защищённую сборку zapret");
 }
 static int FixedJob(string job){
 if(!Admin()||!Installed()||!String.Equals(Application.ExecutablePath,helper,StringComparison.OrdinalIgnoreCase))return 2;
 if(job!="scan"&&job!="check"&&job!="update"&&job!="clean")return 3;
 fixedMode=worker=true;
 home=vault;state=vault+@"\active.txt";status=vault+@"\result.txt";log=vault+@"\service.log";
 using(var gate=new Mutex(false,@"Local\HappyZapretJob-"+Sid())){
 if(!gate.WaitOne(0))return 4;
 try{
 Environment.SetEnvironmentVariable("PATH",Environment.SystemDirectory+";"+Environment.GetFolderPath(Environment.SpecialFolder.Windows)+";"+Environment.SystemDirectory+@"\WindowsPowerShell\v1.0");
 ProtectedState();
 if(job=="clean"){Cleanup();return 0;}
 RunJob(job);return 0;
 }catch(Exception e){Report(e.Message,-1);return 1;}
 finally{gate.ReleaseMutex();}
 }}
 static void Scheduled(string job){
 string output=vault+@"\result.txt";
 var stamp=File.GetLastWriteTimeUtc(output);
 dynamic task=null;Process direct=null;
 if(job=="check"||job=="scan"){
 dynamic folder=Scheduler().GetFolder("\\");
 task=folder.GetTask(NameFor(job)).Run(null);
 }else direct=Process.Start(new ProcessStartInfo(helper,"/fixed "+job){UseShellExecute=true,Verb="runas",WorkingDirectory=vault});
 var sw=Stopwatch.StartNew();bool done=false;
 try{
 while(sw.Elapsed.TotalMinutes<21){
 Thread.Sleep(210);
 if(File.GetLastWriteTimeUtc(output)!=stamp){
 try{
 var now=File.GetLastWriteTimeUtc(output);var l=File.ReadAllLines(output);
 if(l.Length>=2){int pct=int.Parse(l[0]);ui.Post(l[1],pct,l.Length>2?l[2]:"");stamp=now;done=pct==100||pct<0;}
 }catch(IOException){}
 }
 if(direct!=null){if(direct.HasExited)break;}
 else{try{task.Refresh();if((int)task.State!=4&&(int)task.State!=2&&sw.ElapsedMilliseconds>1500)break;}catch{if(sw.ElapsedMilliseconds>1500)break;}}
 }
 if(!done)throw new Exception("Задача не завершилась · проверьте журнал happy zapret");
 ProtectedState();Save();
 }finally{if(direct!=null)direct.Dispose();}
 }
}


