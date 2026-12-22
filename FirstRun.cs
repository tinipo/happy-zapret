
using System;
using System.IO;
using System.Linq;
using System.IO.Compression;
using System.Net;
using System.Security.Cryptography;
using System.Diagnostics;
using System.Windows.Forms;
partial class Watch {
 const string ZapHash="D684DD566FF286A4C4FC5615E06455058859F01E98142E2853468A9509AC3D70";
 const string TgHash="859575CED24C65FADFA189BEF8C75611F3F0A149633E553320434625FA84D67A";
 static string Package(){return Path.Combine(home,"zapret-2.0.0.zip");}
 static void Verify(byte[] bytes,string checksum){
 using(var sha=SHA256.Create())if(BitConverter.ToString(sha.ComputeHash(bytes)).Replace("-","")!=checksum)throw new IOException("Не совпала контрольная сумма SHA-256.");
 }
 static void Fetch(string path,string asset,string hash){
 if(File.Exists(path)){try{Verify(File.ReadAllBytes(path),hash);return;}catch(IOException){}}
 using(var c=Client()){
 var bytes=c.DownloadData("https://github.com/Flowseal/"+asset);
 Verify(bytes,hash);File.WriteAllBytes(path,bytes);
 }}
 static void DownloadZap(){Fetch(Package(),"zapret-discord-youtube/releases/download/2.0.0/zapret-discord-youtube-2.0.0.zip",ZapHash);}
 static void DownloadTG(){Fetch(tgPath,"tg-ws-proxy/releases/download/v1.12.0/TgWsProxy_windows.exe",TgHash);}
 static void CopyFiles(string dest){
 byte[] bytes=File.ReadAllBytes(Package());Verify(bytes,ZapHash);
 using(var stream=new MemoryStream(bytes))
 using(var zip=new ZipArchive(stream,ZipArchiveMode.Read)){
 const string prefix="zapret-discord-youtube-2.0.0/";
 foreach(var entry in zip.Entries){
 if(!entry.FullName.StartsWith(prefix,StringComparison.Ordinal)||entry.Name.Length==0)continue;
 string file=Path.GetFullPath(Path.Combine(dest,entry.FullName.Substring(prefix.Length)));
 if(!file.StartsWith(Path.GetFullPath(dest)+@"\",StringComparison.OrdinalIgnoreCase))throw new IOException("Ошибка пути ZIP");
 Directory.CreateDirectory(Path.GetDirectoryName(file));entry.ExtractToFile(file);
 }}
 if(!File.Exists(dest+@"\bin\winws2.exe")||!File.Exists(dest+@"\general (ALT11).bat")||VersionOf(dest)!="2.0.0")throw new IOException("Неполная сборка");
 }
 static void Shortcut(Environment.SpecialFolder folder,string args){
 dynamic sh=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
 dynamic link=sh.CreateShortcut(Path.Combine(Environment.GetFolderPath(folder),"happy zapret.lnk"));
 link.TargetPath=helper;link.Arguments=args;link.WorkingDirectory=vault;link.IconLocation=helper+",0";link.Save();
 }
 static void LegacyProxy(){
 if(File.Exists(tgPath))return;
 string path=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),@"Downloads\TgWsProxy_windows.exe");
 if(!File.Exists(path)||!File.Exists(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),@"TgWsProxy\config.json")))return;
 try{
 var bytes=File.ReadAllBytes(path);
 Verify(bytes,TgHash);
 tgPath=path;
 }catch(UnauthorizedAccessException){}catch(IOException){}
 }
 static bool FirstRun(){
 try{
 if(Installed()){if(!UpgradeIfNeeded())return false;
 try{ProtectedState();}catch(Exception){
 if(Environment.GetCommandLineArgs().Contains("/startup"))throw;
 var replacement=PickFolder(false);
 if(replacement==null||!LaunchAdmin(helper,"/import \""+replacement+"\""))return false;
 ProtectedState();Save();
 }
 return true;}
 if(!Environment.Is64BitOperatingSystem||Environment.GetEnvironmentVariable("PROCESSOR_ARCHITECTURE")!="AMD64")throw new Exception("Требуется Windows x64.");
 if(Directory.Exists(vault))throw new Exception("В Program Files уже есть happy zapret. Проверьте прежнюю установку.");
 var source=PickFolder(true);if(source==null)return false;
 if(source.Length==0)source=null;
 while(Process.GetProcessesByName("winws").Length+Process.GetProcessesByName("winws2").Length!=0){
 if(MessageBox.Show("Папка выбрана. Закройте уже запущенный zapret, чтобы не запускать два экземпляра. Затем нажмите «Повтор».","happy zapret",MessageBoxButtons.RetryCancel)!=System.Windows.Forms.DialogResult.Retry)return false;
 }
 if(MessageBox.Show((source==null?"Скачать zapret 2.0.0 с GitHub (Flowseal)":"Скопировать сборку из "+source)+" и установить happy zapret в Program Files? Будут созданы ярлык и две задачи Windows для запуска и подбора ALT.","happy zapret",MessageBoxButtons.YesNo)!=System.Windows.Forms.DialogResult.Yes)return false;
 bool tg=Process.GetProcessesByName("TgWsProxy_windows").Length==0&&MessageBox.Show("Скачать и запускать TGWSProxy 1.12.0 для Telegram? При первом запуске подтвердите подключение в Telegram.","happy zapret",MessageBoxButtons.YesNo)==System.Windows.Forms.DialogResult.Yes;
 if(source==null)DownloadZap();
 if(tg){try{DownloadTG();}catch(Exception e){MessageBox.Show("TGWSProxy не загружен. "+e.Message);}}
 if(!SetupOnce(source))return false;
 ProtectedState();Save();Shortcut(Environment.SpecialFolder.Desktop,"");Shortcut(Environment.SpecialFolder.Programs,"");
 if(MessageBox.Show("Запускать happy zapret при входе в Windows?","happy zapret",MessageBoxButtons.YesNo)==System.Windows.Forms.DialogResult.Yes)Shortcut(Environment.SpecialFolder.Startup,"/startup");
 return true;
 }catch(Exception e){MessageBox.Show(e.Message,"happy zapret");return false;}
 }
}
