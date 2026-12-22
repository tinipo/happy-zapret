using System;
using System.IO;
using System.Linq;
using System.Text;
using System.Diagnostics;
using System.Collections.Generic;
using System.Threading;
using System.Windows.Forms;
using System.Drawing;
using System.Text.RegularExpressions;

partial class Watch {
 static bool Same(string a,string b){return string.Equals(a,b,StringComparison.OrdinalIgnoreCase);}
 static string Normalize(string p){
 string full=Path.GetFullPath(p);
 if(full.Length>3)full=full.TrimEnd('\\');
 if(Same(Path.GetFileName(full),"bin")&&File.Exists(Path.Combine(full,"winws2.exe")))full=Path.GetDirectoryName(full);
 return full;
 }
 static bool ValidFolder(string dir){
 try{
 return !String.IsNullOrEmpty(dir)&&File.Exists(Path.Combine(dir,"service.bat"))&&
 File.Exists(Path.Combine(dir,@"bin\winws2.exe"))&&File.Exists(Path.Combine(dir,@"bin\WinDivert.dll"))&&
 Directory.Exists(Path.Combine(dir,"lists"))&&Directory.Exists(Path.Combine(dir,"lua"))&&
 Profiles(dir).Length>0;
 }catch{return false;}
 }
 static string RunningFolder(){
 foreach(var proc in Process.GetProcessesByName("winws2")){
 using(proc){
 var handle=OpenProcess(4096,false,proc.Id);
 if(handle==IntPtr.Zero)continue;
 try{
 int len=32768;var buf=new StringBuilder(len);
 if(QueryFullProcessImageName(handle,0,buf,ref len)){
 var dir=Normalize(Path.GetDirectoryName(buf.ToString()));
 if(ValidFolder(dir))return dir;
 }
 }finally{CloseHandle(handle);}
 }}
 return null;
 }
 static bool Linked(string p){return (File.GetAttributes(p)&FileAttributes.ReparsePoint)!=0;}
 static string[] Discover(IEnumerable<string> seeds){
 var found=new List<string>();
 foreach(string seed in seeds.Where(x=>!String.IsNullOrWhiteSpace(x)).Distinct(StringComparer.OrdinalIgnoreCase)){
 try{
 if(!Directory.Exists(seed)||Linked(seed))continue;
 var dir=Normalize(seed);
 if(ValidFolder(dir)){found.Add(dir);continue;}
 foreach(string sub in Directory.EnumerateDirectories(dir,"*zapret*").Take(60)){
 try{
 if(Linked(sub))continue;
 if(ValidFolder(sub))found.Add(sub);
 else foreach(string child in Directory.EnumerateDirectories(sub,"*zapret*").Take(20))
 if(!Linked(child)&&ValidFolder(child))found.Add(child);
 }catch(IOException){}catch(UnauthorizedAccessException){}
 }
 }catch(IOException){}catch(UnauthorizedAccessException){}catch(ArgumentException){}
 }
 return found.Distinct(StringComparer.OrdinalIgnoreCase).ToArray();
 }
 [System.Runtime.InteropServices.DllImport("shell32.dll")]
 static extern int SHGetKnownFolderPath(ref Guid id,uint flags,IntPtr token,out IntPtr path);
 static string DownloadsFolder(){
 var id=new Guid("374DE290-123F-4565-9164-39C4925E467B");
 IntPtr ptr;
 if(SHGetKnownFolderPath(ref id,0,IntPtr.Zero,out ptr)!=0)return null;
 try{return System.Runtime.InteropServices.Marshal.PtrToStringUni(ptr);}
 finally{System.Runtime.InteropServices.Marshal.FreeCoTaskMem(ptr);}
 }
 static IEnumerable<string> Locations(){
 yield return RunningFolder();yield return root;yield return DownloadsFolder();
 yield return Path.GetDirectoryName(Application.ExecutablePath);
 yield return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),"Downloads");
 yield return Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory);
 yield return Environment.GetFolderPath(Environment.SpecialFolder.MyDocuments);
 yield return Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
 yield return vault;
 foreach(var drive in DriveInfo.GetDrives())if(drive.DriveType==DriveType.Fixed)yield return drive.Name;
 }
 static string PickFolder(bool first){
 using(var dialog=new Form{Text="happy zapret  /  Папка zapret",ClientSize=new Size(710,328),StartPosition=FormStartPosition.CenterScreen,FormBorderStyle=FormBorderStyle.FixedDialog,MaximizeBox=false,MinimizeBox=false,BackColor=Color.FromArgb(23,23,26),ForeColor=Color.White,Font=new Font("Segoe UI",10),Icon=System.Drawing.Icon.ExtractAssociatedIcon(Application.ExecutablePath)}){
 var list=new ListBox{Bounds=new Rectangle(20,73,670,137),HorizontalScrollbar=true,IntegralHeight=false,BackColor=Color.FromArgb(36,36,40),ForeColor=Color.White,BorderStyle=BorderStyle.FixedSingle};
 var statusLine=new Label{Bounds=new Rectangle(20,217,670,47),ForeColor=Color.Gainsboro};
 var use=new Button{Text="Выбрать",Bounds=new Rectangle(560,272,130,36),Enabled=false};
 var cancelButton=new Button{Text="Отмена",Bounds=new Rectangle(440,272,110,36),DialogResult=System.Windows.Forms.DialogResult.Cancel};
 var browse=new Button{Text="Обзор…",Bounds=new Rectangle(20,272,110,36)};
 var download=new Button{Text="Скачать с GitHub",Bounds=new Rectangle(140,272,177,36),Visible=first};
 dialog.Controls.AddRange(new Control[]{new Label{Text="Выберите папку с service.bat и bin\\winws2.exe",Bounds=new Rectangle(20,12,670,32),Font=new Font("Segoe UI",14,System.Drawing.FontStyle.Bold)},new Label{Text="Рабочая копия будет храниться в Program Files. Исходные файлы сохранятся.",Bounds=new Rectangle(20,44,670,26)},list,statusLine,use,cancelButton,browse,download});
 foreach(Button btn in new[]{use,cancelButton,browse,download}){btn.FlatStyle=FlatStyle.Flat;btn.BackColor=Color.FromArgb(48,48,53);}
 dialog.AcceptButton=use;dialog.CancelButton=cancelButton;
 string answer=null;
 list.SelectedIndexChanged+=(s,e)=>{
 string dir=list.SelectedItem as string;use.Enabled=ValidFolder(dir);
 if(use.Enabled)statusLine.Text=(Same(dir,root)&&Installed()?"Активная папка   ·   ":"")+"Профилей ALT — "+Profiles(dir).Length;
 };
 use.Click+=(s,e)=>{if(ValidFolder(list.SelectedItem as string)){answer=(string)list.SelectedItem;dialog.Close();}};
 download.Click+=(s,e)=>{answer="";dialog.Close();};
 browse.Click+=(s,e)=>{
 using(var picker=new FolderBrowserDialog{Description="Выберите каталог zapret или папку bin",ShowNewFolderButton=false}){
 if(picker.ShowDialog(dialog)!=System.Windows.Forms.DialogResult.OK)return;
 var dir=Normalize(picker.SelectedPath);
 if(!ValidFolder(dir)){MessageBox.Show(dialog,"Нужна распакованная сборка Flowseal с service.bat, bin\\winws2.exe, WinDivert.dll, lists, lua и хотя бы одним general (ALT…).bat.","Папка не подходит");return;}
 if(!list.Items.Contains(dir))list.Items.Add(dir);list.SelectedItem=dir;
 }};
 foreach(string dir in Discover(Locations()))list.Items.Add(dir);
 if(list.Items.Count>0)list.SelectedIndex=0;
 else statusLine.Text="Подходящих сборок не найдено. Укажите папку через «Обзор»."+(first?" Можно скачать zapret 2.0.0.":"");
 dialog.ShowDialog();return answer;
 }}
 static void CopyLocal(string source,string dest){
 if(!ValidFolder(source)||new DriveInfo(Path.GetPathRoot(source)).DriveType==DriveType.Network||source.StartsWith(@"\\")||Linked(source))throw new IOException("Выберите локальную папку zapret без ссылок.");
 var profiles=Profiles(source);
 foreach(string sub in new[]{"","bin","lists","lua","utils"}){
 string from=Path.Combine(source,sub),to=Path.Combine(dest,sub);
 Directory.CreateDirectory(to);
 if(!Directory.Exists(from))continue;
 if(Linked(from))throw new IOException("Обнаружена ссылка: "+from);
 foreach(var file in Directory.EnumerateFiles(from)){
 var name=Path.GetFileName(file);
 if(sub==""&&!Same(name,"service.bat")&&!(name.EndsWith(".bat",StringComparison.OrdinalIgnoreCase)&&profiles.Contains(Path.GetFileNameWithoutExtension(name)))&&!Same(name,"hosts"))continue;
 if(sub=="utils"&&!name.EndsWith(".enabled",StringComparison.OrdinalIgnoreCase))continue;
 if(Linked(file))throw new IOException("Обнаружена ссылка: "+name);
 File.Copy(file,Path.Combine(to,name),false);
 }}
 if(!ValidFolder(dest))throw new IOException("Скопированы не все файлы сборки.");
 }
 static bool Trust(string dir){
 return MessageBox.Show("Источник: "+dir+"\n\nСкрипты BAT, Lua и файлы из bin будут скопированы и запускаться с правами администратора. Выбирайте только доверенную сборку. Продолжить?","happy zapret",MessageBoxButtons.YesNo,MessageBoxIcon.Warning,MessageBoxDefaultButton.Button2)==System.Windows.Forms.DialogResult.Yes;
 }
 static string ProfileOrDefault(string dir,string wanted){
 var profiles=Profiles(dir);
 return profiles.Contains(wanted)?wanted:profiles.FirstOrDefault(x=>x=="general (ALT11)")??profiles.First();
 }
 static int Import(string dir){
 try{
 if(!Admin()||!Installed()||!Same(Application.ExecutablePath,helper))return 2;
 dir=Normalize(dir);if(!Trust(dir))return 1;
 using(var gate=new Mutex(false,@"Local\HappyZapretJob-"+Sid())){
 if(!gate.WaitOne(0))throw new Exception("Дождитесь завершения проверки.");
 try{
 fixedMode=true;state=vault+@"\active.txt";
 try{ProtectedState();}catch{
 if(Process.GetProcessesByName("winws2").Length!=0)throw;
 root=vault+@"\zapret";alt="general (ALT11)";
 }
 string old=root,prior=alt;
 string staging=vault+@"\build-"+Guid.NewGuid().ToString("N"),dest=staging+@"\zapret";
 CopyLocal(dir,dest);File.WriteAllText(staging+@"\.managed","import");
 var selected=ProfileOrDefault(dest,prior);
 bool running=Active()!=null;
 if(running)Stop();
 try{
 root=dest;alt=selected;StartAlt(selected);Save();
 }catch{
 try{Stop();}finally{root=old;alt=prior;if(running)StartAlt(prior);}
 throw;
 }
 return 0;
 }finally{gate.ReleaseMutex();}
 }
 }catch(Exception e){MessageBox.Show(e.Message,"happy zapret");return 1;}
 }
 static bool LaunchAdmin(string exe,string args){
 using(var p=Process.Start(new ProcessStartInfo(exe,args){UseShellExecute=true,Verb="runas",WorkingDirectory=Environment.SystemDirectory})){
 p.WaitForExit();return p.ExitCode==0;
 }}
 async void SelectFolder(){
 if(busy)return;
 busy=true;
 try{
 var dir=PickFolder(false);
 if(dir==null||Same(dir,root))return;
 if(System.Windows.MessageBox.Show(this,"При смене папки соединения могут прерваться. Запустить сборку из новой копии?","happy zapret",System.Windows.MessageBoxButton.YesNo)!=System.Windows.MessageBoxResult.Yes)return;
 if(!await System.Threading.Tasks.Task.Run(()=>LaunchAdmin(helper,"/import \""+dir+"\"")))return;
 ProtectedState();Save();RefreshTitle();Reset();
 }catch(Exception e){Report(e.Message,-1);return;}
 finally{busy=false;}
 Job("check");
 }
}
