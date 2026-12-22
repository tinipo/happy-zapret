using System;
using System.IO;
using System.IO.Compression;
using System.Net;
using System.Text;
using System.Linq;
using System.Text.RegularExpressions;
using System.Security.Cryptography;
using System.Web.Script.Serialization;
using Microsoft.VisualBasic.FileIO;
partial class Watch {
 public class Asset{public string name{get;set;}public string digest{get;set;}public string browser_download_url{get;set;}}
 public class Release{public string tag_name{get;set;}public Asset[] assets{get;set;}}
 static string latest,url,hash;
 static WebClient Client(){
 var c=new WebClient();c.Headers["User-Agent"]="ZapretWatch/1.0";c.Proxy=null;return c;
 }
 static bool Latest(){
 Report("Проверяю релизы Flowseal на GitHub",15);
 using(var c=Client()){
 var r=new JavaScriptSerializer().Deserialize<Release>(c.DownloadString("https://api.github.com/repos/Flowseal/zapret-discord-youtube/releases/latest"));
 latest=r.tag_name.TrimStart('v');
 if(!Regex.IsMatch(latest,@"^\d+\.\d+\.\d+([a-z])?$"))throw new Exception("Неизвестный формат версии");
 var a=r.assets.FirstOrDefault(x=>x.name=="zapret-discord-youtube-"+latest+".zip");
 if(a==null||a.digest==null||!Regex.IsMatch(a.digest,"^sha256:[a-f0-9]{64}$")||a.browser_download_url!="https://github.com/Flowseal/zapret-discord-youtube/releases/download/"+r.tag_name+"/"+a.name)throw new Exception("Нет ZIP с контрольной суммой");
 url=a.browser_download_url;hash=a.digest.Substring(7);
 string local=VersionOf(root);
 int diff=new Version(latest.TrimEnd("abcdefghijklmnopqrstuvwxyz".ToCharArray())).CompareTo(new Version(local.TrimEnd("abcdefghijklmnopqrstuvwxyz".ToCharArray())));
 return diff>0||(diff==0&&String.CompareOrdinal(latest,local)>0);
 }}
 static void Prepare(string zip,string dest){
 Report("Сверяю SHA-256 архива",36);
 using(var sha=SHA256.Create())using(var stream=File.OpenRead(zip)){
 if(BitConverter.ToString(sha.ComputeHash(stream)).Replace("-","").ToLowerInvariant()!=hash)throw new Exception("Архив не прошёл проверку SHA-256");}
 ZipFile.ExtractToDirectory(zip,dest);
 string target=dest+@"\zapret-discord-youtube-"+latest;
 if(!File.Exists(target+@"\bin\winws2.exe")||VersionOf(target)!=latest||!File.Exists(target+@"\"+alt+".bat"))throw new Exception("Сборка несовместима с текущим ALT");
 Report("Переношу пользовательские списки и настройки",58);
 foreach(var dir in new[]{"","lists","utils","bin"}){
 foreach(var f in Directory.GetFiles(Path.Combine(root,dir))){
 var name=Path.GetFileName(f);
 if(Regex.IsMatch(name,@"^hosts($|\.)",RegexOptions.IgnoreCase)||(dir=="lists"&&(name.EndsWith("-user.txt")||name.StartsWith("ipset-all.txt")))||(dir=="utils"&&name.EndsWith(".enabled"))) File.Copy(f,Path.Combine(target,dir,name),true);
 }}
 var path=@"\general (ALT11).bat";
 if(File.Exists(root+path)&&File.ReadAllText(root+path).Contains("Minecraft Hypixel")){
 var txt=File.ReadAllText(target+path);
 if(!txt.Contains("Minecraft Hypixel")){
 string mark="%YoutubeWSProfile% ^";
 if(!txt.Contains(mark)||!txt.Contains("8443,%GameFilterTCP%"))throw new Exception("Не удалось перенести Hypixel · обновление отменено");
 var block="--name=\"Minecraft Hypixel\" ^\r\n--filter-tcp=25565 ^\r\n--import=i ^\r\n--out-range=-n3 ^\r\n--payload=all ^\r\n--lua-desync=multisplit:pos=1:seqovl=568:seqovl_pattern=tls_4pda:payload=all ^\r\n--new ^\r\n\r\n";
 txt=txt.Replace("8443,%GameFilterTCP%","8443,25565,%GameFilterTCP%").Replace(mark,block+mark);
 File.WriteAllText(target+path,txt,new UTF8Encoding(false));
 }}
 File.WriteAllText(dest+@"\.managed",latest);
 }
 static void UpdateZapret(){
 if(!Latest()){Report("Установлена актуальная версия "+VersionOf(root),100);return;}
 string old=root,prev=alt,dir=home+@"\build-"+Guid.NewGuid().ToString("N"),zip=dir+".zip";
 try{
 Report("Скачиваю zapret "+latest,25);
 using(var c=Client())c.DownloadFile(url,zip);
 Prepare(zip,dir);CheckCancel();
 bool running=Active()!=null;
 Stop();
 root=dir+@"\zapret-discord-youtube-"+latest;
 try{
 StartAlt(prev);
 if(!Check())Scan();
 }catch{
 try{Stop();}finally{root=old;alt=prev;Save();if(running)StartAlt(prev);}
 throw new Exception("Обновление отменено · восстановлена "+VersionOf(old));
 }
 Report("zapret "+latest+" установлен · "+Short(alt)+" работает",100);
 }finally{if(File.Exists(zip))File.Delete(zip);}
 }
 static void Cleanup(){
 int count=0;
 foreach(string dir in Directory.GetDirectories(home,"build-*")){
 if(!Regex.IsMatch(Path.GetFileName(dir),"^build-[0-9a-f]{32}$")||!File.Exists(dir+@"\.managed")||root.StartsWith(dir+@"\",StringComparison.OrdinalIgnoreCase)||(File.GetAttributes(dir)&FileAttributes.ReparsePoint)!=0)continue;
 if(Directory.GetFiles(dir,"hosts*",System.IO.SearchOption.AllDirectories).Length>0)continue;
 FileSystem.DeleteDirectory(dir,UIOption.OnlyErrorDialogs,RecycleOption.SendToRecycleBin);count++;
 }
 Report("Старых сборок отправлено в корзину: "+count,100);
 }
}
