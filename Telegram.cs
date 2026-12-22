using System;
using System.IO;
using System.Linq;
using System.Diagnostics;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Windows.Controls;
using System.Windows;
using System.Text.RegularExpressions;
partial class Watch {
#if SHARE
 static string tgPath=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),@"Zapret Watch\TgWsProxy_windows.exe");
#else
 static string tgPath=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),@"Downloads\TgWsProxy_windows.exe");
#endif
 const string releases="https://github.com/Flowseal/tg-ws-proxy/releases/latest";
 TextBlock tgStatus,tgVersion,tgPop;
 Button tgButton;
 string tgLocal,tgResult="Ожидание",tgUpgrade="";
 bool tgNew;
 class Settings{public int port{get;set;}public string host{get;set;}}
 [DllImport("iphlpapi.dll")]static extern int GetExtendedTcpTable(IntPtr buffer,ref int length,bool sort,int family,int type,int reserved);
 static int Connections(int[] ids,int port,IPAddress address){
 int bytes=0;GetExtendedTcpTable(IntPtr.Zero,ref bytes,false,2,5,0);
 if(bytes<4)return -1;
 var ptr=Marshal.AllocHGlobal(bytes);
 try{
 if(GetExtendedTcpTable(ptr,ref bytes,false,2,5,0)!=0)return -1;
 bool bound=false;int count=0;
 for(int i=0;i<Marshal.ReadInt32(ptr);i++){
 int o=4+i*24;
 if(!ids.Contains(Marshal.ReadInt32(ptr,o+20)))continue;
 int state=Marshal.ReadInt32(ptr,o);
 int local=(ushort)IPAddress.NetworkToHostOrder(Marshal.ReadInt16(ptr,o+8));
 var host=new IPAddress((long)(uint)Marshal.ReadInt32(ptr,o+4));
 if(state==2&&local==port&&(host.Equals(address)||host.Equals(IPAddress.Any)))bound=true;
 if(state==5&&local!=port&&!IPAddress.IsLoopback(new IPAddress((long)(uint)Marshal.ReadInt32(ptr,o+12))))count++;
 }
 return bound?count:-1;
 }finally{Marshal.FreeHGlobal(ptr);}
 }
 static int[] TgIds(){
 return Process.GetProcessesByName("TgWsProxy_windows").Select(p=>{try{return String.Equals(p.MainModule.FileName,tgPath,StringComparison.OrdinalIgnoreCase)?p.Id:0;}catch{return 0;}finally{p.Dispose();}}).Where(id=>id>0).ToArray();
 }
 static string LocalTest(){
 if(!File.Exists(tgPath))return "TGWSProxy не установлен";
 string cfg=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),@"TgWsProxy\config.json");
 if(!File.Exists(cfg)&&TgIds().Length==0&&!Admin()){using(Process.Start(new ProcessStartInfo(tgPath){WorkingDirectory=Path.GetDirectoryName(tgPath),UseShellExecute=false})){} for(int i=0;i<60&&!File.Exists(cfg);i++)Thread.Sleep(250);if(!File.Exists(cfg))return "Завершите настройку TGWSProxy";} var c=new JavaScriptSerializer().Deserialize<Settings>(File.ReadAllText(cfg));
 if(c.port<1||c.port>65535)return "Проверьте порт в config.json";
 IPAddress ip;
 if(c.host=="localhost"||c.host=="0.0.0.0")ip=IPAddress.Loopback;
 else if(!IPAddress.TryParse(c.host,out ip)||ip.AddressFamily!=AddressFamily.InterNetwork||!IPAddress.IsLoopback(ip))return "Проверка доступна на локальном IPv4";
 int[] ids=TgIds();
 if(ids.Length==0){
 if(Admin())return "Запустите happy zapret без повышения прав";
 if(System.Net.NetworkInformation.IPGlobalProperties.GetIPGlobalProperties().GetActiveTcpListeners().Any(e=>e.Port==c.port&&(e.Address.Equals(ip)||e.Address.Equals(IPAddress.Any))))return "Порт занят другой программой";
 using(Process.Start(new ProcessStartInfo(tgPath){WorkingDirectory=Path.GetDirectoryName(tgPath),UseShellExecute=false})){}
 }
 for(int i=0;i<32;i++){
 int n=Connections(TgIds(),c.port,ip);
 if(n>=0){
 using(var client=new TcpClient()){
 if(!client.ConnectAsync(ip,c.port).Wait(2000)||!client.Connected)return "Нет ответа на порту "+c.port;
 }
 if(n==0&&i<12){Thread.Sleep(300);continue;}
 return "Порт "+c.port+" открыт  ·  "+(n==0?"нет внешних соединений":"внешних TCP: "+n);
 }
 Thread.Sleep(350);
 }
 return "Нет слушателя на порту "+c.port;
 }
 static string ReadTgVersion(){
 if(!File.Exists(tgPath))return "—";
 var v=FileVersionInfo.GetVersionInfo(tgPath);return v.FileMajorPart+"."+v.FileMinorPart+"."+v.FileBuildPart;
 }
 static string LatestTg(string local){
 var req=(HttpWebRequest)WebRequest.Create("https://api.github.com/repos/Flowseal/tg-ws-proxy/releases/latest");
 req.UserAgent="ZapretWatch/2";req.Timeout=7000;req.ReadWriteTimeout=7000;
 using(var response=req.GetResponse())using(var stream=new StreamReader(response.GetResponseStream())){
 var r=new JavaScriptSerializer().Deserialize<Release>(stream.ReadToEnd());
 string v=r.tag_name.TrimStart('v');
 if(!Regex.IsMatch(v,@"^\d+\.\d+\.\d+$")||!r.assets.Any(a=>a.name=="TgWsProxy_windows.exe"))return "нет EXE";
 return new Version(v)>new Version(local)?"доступна "+v:"актуально";
 }}
 void TgView(){
 tgStatus.Text=tgResult;tgVersion.Text="v"+tgLocal+"  /  "+tgUpgrade;
 tgPop.Text="TGWS  ·  "+(tgNew?tgUpgrade+"  ·  "+tgResult.Split('·')[0]:tgResult);
 tgButton.Content=tgNew?"Обновить ↗":"Релизы ↗";
 }
 async Task Telegram(bool run){
 try{
 tgLocal=ReadTgVersion();tgUpgrade="проверяю…";if(run)tgResult="Проверяю прокси…";TgView();
 var remote=Task.Run(()=>{try{return LatestTg(tgLocal);}catch{return "нет связи с GitHub";}});
 if(run){try{tgResult=await Task.Run(()=>LocalTest());}catch{tgResult="Ошибка запуска или подключения";}TgView();}
 tgUpgrade=await remote;tgNew=tgUpgrade.StartsWith("доступна");TgView();
 try{File.AppendAllText(log,DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss")+"  TGWSProxy "+tgLocal+" · "+tgResult+" · "+tgUpgrade+Environment.NewLine);}catch{}
 }catch{tgStatus.Text=tgPop.Text="TGWSProxy · ошибка проверки";}
 }
}


