using System;
using System.IO;
using System.Net;
using System.Diagnostics;
using System.Text;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Collections.Generic;
using System.Security.Principal;
using System.Windows.Forms;
partial class Watch {
 static string home=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"Zapret Watch");
#if SHARE
 static string original=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),@"happy zapret\zapret");
#else
 static string original=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),@"Downloads\zapret-discord-youtube-1.10.3");
#endif
 static string state=home+@"\active.txt", log=home+@"\watch.log", status=home+@"\status.txt", cancel=home+@"\cancel";
 static string root,alt;
 static bool worker,testing;
 static Watch ui;
 static void LoadState(){
 if(fixedMode){ProtectedState();return;} root=original; alt="general (ALT11)";
 if(File.Exists(state)){var lines=File.ReadAllLines(state);if(lines.Length>=2){root=lines[0];alt=lines[1];}}
 }
 static void Save(){
 File.WriteAllLines(state+".tmp",new[]{root,alt});
 if(File.Exists(state)) File.Replace(state+".tmp",state,null);else File.Move(state+".tmp",state);
 }
 static void Report(string s,int n){
 if(testing){Console.WriteLine(s);return;}
 try{File.AppendAllText(log,DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss")+"  "+s+Environment.NewLine);}catch{}
 if(worker){try{File.WriteAllLines(status,new[]{n.ToString(),s,data});}catch{}}
 else ui.Post(s,n,data);
 }
 static string Short(string a){return a.Replace("general (","").TrimEnd(')');}
 static string VersionOf(string dir){return Regex.Match(File.ReadAllText(dir+@"\service.bat"),@"LOCAL_VERSION=([\w.]+)").Groups[1].Value;}
 static string[] Choices(){return Directory.GetFiles(root,"general*.bat").Select(x=>Path.GetFileNameWithoutExtension(x)).Where(x=>Regex.IsMatch(x,@"^general \(ALT\d*\)$")).OrderBy(x=>x.Length).ThenBy(x=>x).ToArray();}
 [DllImport("kernel32.dll")]static extern IntPtr OpenProcess(int access,bool inherit,int id);
 [DllImport("kernel32.dll",CharSet=CharSet.Unicode)]static extern bool QueryFullProcessImageName(IntPtr h,int f,StringBuilder b,ref int n);
 [DllImport("kernel32.dll")]static extern bool CloseHandle(IntPtr h);
 static Process Active(){
 var ps=Process.GetProcessesByName("winws2");
 if(ps.Length>1||Process.GetProcessesByName("winws").Length>0)throw new Exception("Запущен другой экземпляр zapret");
 if(ps.Length==0)return null;
 var p=ps[0];int n=2048;var b=new StringBuilder(n);var h=OpenProcess(4096,false,p.Id);
 try{if(!QueryFullProcessImageName(h,0,b,ref n)||!String.Equals(b.ToString(),root+@"\bin\winws2.exe",StringComparison.OrdinalIgnoreCase))throw new Exception("Другая папка zapret · "+b);}finally{CloseHandle(h);}
 return p;
 }
 static void Detect(){
 var p=Active();if(p==null)return;
 string title=p.MainWindowTitle;
 var found=Choices().FirstOrDefault(x=>title.EndsWith(x,StringComparison.OrdinalIgnoreCase));
 if(found!=null){bool changed=alt!=found||!File.Exists(state);alt=found;if(changed&&!testing)Save();}
 else if(title.Length>0&&title.Contains("general")) throw new Exception("Открыт другой профиль zapret");
 }
 static int owned=-1;
 static void Stop(){
 var p=Active();if(p==null)return;
 if(!p.MainWindowTitle.EndsWith(alt,StringComparison.OrdinalIgnoreCase)&&p.Id!=owned)throw new Exception("Профиль изменён извне");
 p.Kill();if(!p.WaitForExit(4500))throw new Exception("Не удалось остановить "+Short(alt));
 Thread.Sleep(350);
 }
 static void StartAlt(string name){
 if(!Choices().Contains(name))throw new Exception("Нет файла "+name+".bat");
 if(Active()!=null)throw new Exception("zapret уже работает");
 alt=name;
 var info=new ProcessStartInfo(Environment.SystemDirectory+@"\cmd.exe","/d /c \"\""+name+".bat\"\""){WorkingDirectory=root,UseShellExecute=false,CreateNoWindow=true};
 info.EnvironmentVariables["NO_UPDATE_CHECK"]="1";
 using(var cmd=Process.Start(info)){if(!cmd.WaitForExit(12500)){cmd.Kill();throw new Exception("Истекло время запуска");}}
 Thread.Sleep(1250);var p=Active();if(p==null)throw new InvalidOperationException(Short(name)+" не запустился");
 owned=p.Id;
 }
 static int Probe(string url,int code,string marker){
 try{
 var w=(HttpWebRequest)WebRequest.Create(url); w.Proxy=null;w.KeepAlive=false;w.AllowAutoRedirect=false;w.Timeout=5500;w.ReadWriteTimeout=4500;w.UserAgent="Mozilla/5.0 (Windows NT 10.0; Win64; x64) ZapretWatch/1.0";
 var sw=Stopwatch.StartNew();
 using(var r=(HttpWebResponse)w.GetResponse()){
 if((int)r.StatusCode!=code)return -1;
 if(marker=="jpeg"){using(var stream=r.GetResponseStream()){if(stream.ReadByte()!=255||stream.ReadByte()!=216)return -1;}}
 else if(marker!=null){using(var sr=new StreamReader(r.GetResponseStream()))if(!sr.ReadToEnd().Contains(marker))return -1;}
 return (int)sw.ElapsedMilliseconds;
 }}catch{return -1;}
 }
 static string data="";
 static int Cloud(string group){
 try{
 var req=(HttpWebRequest)WebRequest.Create("https://speed.cloudflare.com/__down?bytes=0&test="+Guid.NewGuid().ToString("N"));
 req.Proxy=null;req.ConnectionGroupName=group;req.KeepAlive=true;req.AllowAutoRedirect=false;
 req.Timeout=3000;req.ReadWriteTimeout=3000;req.UserAgent="happy-zapret/1.0";
 var sw=Stopwatch.StartNew();
 using(var r=(HttpWebResponse)req.GetResponse()){
 int elapsed=Math.Max(1,(int)sw.ElapsedMilliseconds);
 if(r.StatusCode!=HttpStatusCode.OK||String.IsNullOrEmpty(r.Headers["CF-Ray"])||r.GetResponseStream().ReadByte()!=-1)return -1;
 return elapsed;
 }
 }catch{return -1;}
 }
 static int Jitter(int[] a){
 int sum=0,pairs=0;
 for(int i=1;i<a.Length;i++)if(a[i]>=0&&a[i-1]>=0){sum+=Math.Abs(a[i]-a[i-1]);pairs++;}
 return pairs==0?-1:(int)Math.Round((double)sum/pairs);
 }
 static int Score(int[] a,int[] b,int[] c){
 if(a.Contains(-1)||b.Contains(-1))return -1;
 int bad=c.Count(v=>v<0);
 int cf=bad==c.Length?12000:2*Median(c)+3*Math.Max(0,Jitter(c))+6000*bad/c.Length;
 return Median(a)+Median(b)+cf;
 }
 static string Result(){
 return Short(alt)+" работает · "+(cloudFailures==0?"все тесты пройдены":"Cloudflare: ошибок "+cloudFailures);
 }
 static int cloudFailures;
 static int Median(int[] series){
 var good=series.Where(v=>v>=0).OrderBy(v=>v).ToArray();
 return good.Length==0?-1:(good[good.Length/2]+good[(good.Length-1)/2])/2;
 }
 static int Spread(int[] a){var g=a.Where(v=>v>=0).ToArray();return g.Length<2?0:g.Max()-g.Min();}
 static string Stats(int[] a){if(Median(a)<0)return "нет ответа, 0/"+a.Length;return Median(a)+" мс, разброс "+Spread(a)+" мс, "+a.Count(v=>v>=0)+"/"+a.Length;}
 static string Grade(int[] y,int[] d){
 if(y.Contains(-1)||d.Contains(-1))return "Есть сбои";
 int m=Math.Max(Median(y),Median(d)),r=Math.Max(Spread(y),Spread(d));
 return m>1200?"Медленно":r>500?"Большой разброс":m<=400?"Быстро":"Нормально";
 }
 static int Test(int percent,int step){
 string label=Short(alt);
 int count=step==1?3:5;
 var ys=new List<int>();var ds=new List<int>();var cs=new List<int>();
 string group=Guid.NewGuid().ToString("N");
 try{
 Report(label+"  /  Соединение с Cloudflare",percent);
 var warm=Task.Run(()=>Cloud(group));
 for(int i=0;i<count;i++){
 if(!testing)CheckCancel();
 data=label+"|"+count+"|"+String.Join(",",ys)+"|"+String.Join(",",ds)+"|"+String.Join(",",cs);
 Report(label+"  /  YouTube + Discord + Cloudflare   "+(i+1)+" из "+count,percent+(i*step*2)/count);
 var cloud=Task.Run(()=>{warm.Wait();return Cloud(group);});
 var pic=Task.Run(()=>Probe("https://i.ytimg.com/vi/dQw4w9WgXcQ/default.jpg",200,"jpeg"));
 var dc=Task.Run(()=>Probe("https://discord.com/api/v10/gateway",200,"wss://gateway.discord.gg"));
 int y=Probe("https://www.youtube.com/generate_204",204,null);
 if(!testing)CheckCancel();ys.Add(pic.Result<0||y<0?-1:Math.Max(pic.Result,y));ds.Add(dc.Result);cs.Add(cloud.Result);
 if(i+1<count)Thread.Sleep(140);
 }
 data=label+"|"+count+"|"+String.Join(",",ys)+"|"+String.Join(",",ds)+"|"+String.Join(",",cs);
 int[] a=ys.ToArray(),b=ds.ToArray(),c=cs.ToArray();cloudFailures=c.Count(v=>v<0);
 Report(label+" · YouTube "+Stats(a)+" · Discord "+Stats(b)+" · Cloudflare "+Stats(c)+" · джиттер "+(Jitter(c)<0?"—":Jitter(c)+" мс"),percent+step*2);
 return Score(a,b,c);
 }finally{ServicePointManager.FindServicePoint(new Uri("https://speed.cloudflare.com/"),null).CloseConnectionGroup(group);}
 }
 static bool Check(){
 for(int i=0;i<2;i++){
 if(Test(i==0?4:51,22)>=0&&Active()!=null){Save();Report(Result(),100);return true;}
 if(i==0){Report("Ошибка подключения · повторяю проверку",49);Thread.Sleep(2200);}
 }return false;
 }
 static void CheckCancel(){if(File.Exists(cancel))throw new OperationCanceledException("Подбор отменён");}
 static void Scan(bool compare=false){
 var rows=new List<string>();string prior="";
 var old=alt;var list=Choices();var scores=new Dictionary<string,int>();var reliable=new HashSet<string>();
 bool ok=false;
 try{
 for(int i=0;i<list.Length;i++){
 CheckCancel();data="";int pct=5+75*i/list.Length;
 Report("Подбор "+(i+1)+" из "+list.Length+"  ·  "+Short(list[i]),pct);
 Stop();try{StartAlt(list[i]);}catch(InvalidOperationException e){Report(e.Message,pct);rows.Add(Short(list[i]));continue;}
 int s=Test(pct,1);CheckCancel();
 rows.Add(Active()==null?Short(list[i]):data);if(list[i]==old)prior=data;
 if(s>=0&&Active()!=null){scores[alt]=s;if(cloudFailures==0)reliable.Add(alt);Report(Short(alt)+" · оценка "+s+" (меньше лучше)",pct+2);}
 }
 if(compare){
 CheckCancel();Stop();StartAlt(old);Save();ok=true;
 File.WriteAllLines(TableFile(),rows);
 data=prior;Report("Сравнение завершено · активен "+Short(old),100);return;
 }
 foreach(var item in scores.OrderBy(x=>x.Value)){
 CheckCancel();Stop();StartAlt(item.Key);
 Report("Подтверждаю результат "+Short(alt),86);
 reliable.Remove(item.Key);
 if(Test(87,4)>=0&&Active()!=null){CheckCancel();if(cloudFailures>0&&reliable.Count>0)continue;Save();ok=true;Report(Result()+" · из "+list.Length,100);return;}
 }
 throw new Exception("Нет рабочего ALT · возвращаю "+Short(old));
 }finally{if(!ok){Stop();StartAlt(old);Save();}}
 }
 static bool Admin(){return new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator);}
 static void RunJob(string job){
 LoadState();if(!fixedMode&&Installed()&&Process.GetProcessesByName("winws2").Length==0)ProtectedState();Detect();
 if(job=="update"){UpdateZapret();return;}
 if(job=="scan"){DispatchScan();return;}
 if(Active()==null){
 if(!Admin()){Elevate("check");return;}
 Report("Запускаю "+Short(alt),6);
 try{StartAlt(alt);}catch(InvalidOperationException){Scan();return;}
 }
 if(Check())return;CheckCancel();
 Report("Сбой "+Short(alt)+" · проверяю подключение",96);
 if(Probe("https://www.msftconnecttest.com/connecttest.txt",200,"Microsoft Connect Test")<0&&Probe("https://www.google.com/generate_204",204,null)<0)
 throw new Exception("Сеть недоступна · ALT оставлен без изменений");
 Report("Ошибка "+Short(alt)+" · начинаю подбор ALT",3);Thread.Sleep(1400);
 if(Admin())Scan();else Elevate("scan");
 }
 static void Elevate(string job){if(Installed()){Scheduled(job);return;} if(job=="check"||job=="scan"){if(!SetupOnce())throw new Exception("Настройка отменена");Scheduled(job);return;}
 Report("Нужны права администратора для управления zapret",4);
 File.Delete(status);
 using(var p=Process.Start(new ProcessStartInfo(Application.ExecutablePath,"/worker "+job){UseShellExecute=true,Verb="runas",WorkingDirectory=home})){
 string last="";
 do{try{var l=File.ReadAllLines(status);if(l.Length>=2&&l[1]!=last){last=l[1];ui.Post(last,int.Parse(l[0]),l.Length>2?l[2]:"");}}catch{}}
 while(!p.WaitForExit(180));
 LoadState();
 if(File.Exists(status)){var l=File.ReadAllLines(status);if(l.Length>=2)ui.Post(l[1],int.Parse(l[0]),l.Length>2?l[2]:"");}
 else throw new Exception("Помощник завершился без результата");
 }
 }
}


