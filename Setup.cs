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

 static string InstallReason(int code){
 switch(code){
 case 2:return "Для установки нужны права администратора той же учётной записи.";
 case 3:return "Сейчас выполняется проверка ALT. Повторите после её окончания.";
 case 4:return "Сборка изменилась или недоступна. Выберите другую папку или загрузку с GitHub.";
 case 5:return "Эта установка принадлежит другому пользователю. Его настройки сохранены.";
 case 6:return "Не удалось записать файлы. Проверьте права на папку и свободное место.";
 case 7:return "Выбор локальной сборки отменён. Можно выбрать другую или скачать с GitHub.";
 case 8:return "Путь установки содержит ссылку. Выберите обычный локальный каталог.";
 case 9:return "Не удалось обновить задачи. Проверьте доступность Планировщика Windows.";
 default:return "Не удалось завершить установку. Повторите попытку.";
 }}
 static void ReplaceText(string target,string value){
 var temp=target+"."+Guid.NewGuid().ToString("N");File.WriteAllText(temp,value);
 if(File.Exists(target))File.Replace(temp,target,null);else File.Move(temp,target);
 }
 static string StageCopy(string source,string old){
 if(source=="/keep"){
 if(old==null||!ValidFolder(old))throw new IOException("Сборка недоступна");
 return old;
 }
 string stage=vault+@"\build-"+Guid.NewGuid().ToString("N");
 string dest=stage+@"\zapret";
 if(source==null)CopyFiles(dest);else CopyLocal(Normalize(source),dest);
 File.WriteAllText(stage+@"\.managed","setup");
 return dest;
 }
 static int Install(string source){
 if(!Admin())return 2;
 using(var gate=new Mutex(false,@"Local\HappyZapretJob-"+Sid())){
 try{if(!gate.WaitOne(TimeSpan.FromMinutes(4)))return 3;}catch(AbandonedMutexException){}
 try{
 if(Directory.Exists(vault)&&Linked(vault))return 8;
 if(File.Exists(ready)&&!Installed()&&System.Text.RegularExpressions.Regex.IsMatch(File.ReadAllText(ready).Trim(),@"^S-1-\d+-"))return 5;
 foreach(var f in new[]{helper,TrayPath,ready,vault+@"\active.txt",vault+@"\service.log",vault+@"\result.txt",vault+@"\comparison.txt"}){
 if(File.Exists(f)&&Linked(f))return 8;
 }
 string old=CurrentCopy(),dest=old;
 if(source=="/keep"&&old==null)return 4;
 if(source!="/keep"&&source!=null&&(!ValidFolder(source)||!Trust(source)))return 7;
 Directory.CreateDirectory(vault);
 try{dest=StageCopy(source,old);}catch{return 4;}
 string stateFile=vault+@"\active.txt";
 string last=File.Exists(stateFile)?File.ReadAllLines(stateFile).Skip(1).FirstOrDefault():alt;
 string selected=ProfileOrDefault(dest,last);
 string staged=helper+"."+Guid.NewGuid().ToString("N");
 File.Copy(Application.ExecutablePath,staged);
 try{Register("check");Register("scan");}catch{return 9;}
 if(File.Exists(helper)){
 string backup=helper+".previous";
 if(File.Exists(backup)&&Linked(backup))return 8;
 ClosePreviousUI();
 StopIdle();
 File.Replace(staged,helper,backup);
 }else File.Move(staged,helper);
 DeployTray();
 ReplaceText(stateFile,dest+Environment.NewLine+selected+Environment.NewLine);
 ReplaceText(ready,Sid());
 return 0;
 }catch{return 6;}finally{gate.ReleaseMutex();}
 }}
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


