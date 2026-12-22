using System;
using System.IO;
using System.Net;
using System.Diagnostics;
using System.Windows;
using System.Windows.Input;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using System.Windows.Shapes;
using System.Threading;
using System.Threading.Tasks;
using System.Linq;
using System.Runtime.InteropServices;
using Forms=System.Windows.Forms;
using Path=System.IO.Path;
using Timer=System.Windows.Threading.DispatcherTimer;
partial class Watch:Window {
 static EventWaitHandle show;
 static Application app;
 Forms.NotifyIcon tray=new Forms.NotifyIcon();
 Window pop=new Window();
 bool busy,exit,waiting;
 void WaitForZapret(){
 waiting=true;detail.Text="Ожидаю завершения другого zapret. Второй экземпляр не запущен.";
 quality.Text="Внешний zapret";Report(detail.Text,100);
 }
 Timer hide=new Timer{Interval=TimeSpan.FromSeconds(9)},poll=new Timer{Interval=TimeSpan.FromMilliseconds(360)},anim=new Timer{Interval=TimeSpan.FromMilliseconds(100)};
 TextBlock title,build,detail,quality,clock,pt,pm,pp,percent,pgrade,when;
 Button go,scan,update,stop,clean,auto;
 Rectangle bar,line;
 string startup=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Startup),"happy zapret.lnk");
 static Brush Ink(byte a){return new SolidColorBrush(Color.FromArgb(a,255,255,255));}
 [StructLayout(LayoutKind.Sequential)]struct Accent {public int State,Flags,Color,Animation;}
 [StructLayout(LayoutKind.Sequential)]struct Attr {public int Key;public IntPtr Ptr;public int Size;}
 [DllImport("user32.dll")]static extern int SetWindowCompositionAttribute(IntPtr h,ref Attr attr);
 static Canvas Surface(Window w,int width,int height){
 w.WindowStyle=WindowStyle.None;w.ResizeMode=ResizeMode.NoResize;w.AllowsTransparency=true;w.Background=Brushes.Transparent;
 w.Width=width;w.Height=height;
 var c=new Canvas{Width=width,Height=height,ClipToBounds=true,Background=new SolidColorBrush(Color.FromArgb(104,0,0,0))};
 w.Content=new Viewbox{Child=c};w.SourceInitialized+=(s,e)=>Backdrop(w,c);
 Put(c,new Rectangle{Stroke=Ink(90),StrokeThickness=1,IsHitTestVisible=false},0,0,width,height);
 return c;
 }
 static T Put<T>(Canvas c,T v,int x,int y,int w,int h)where T:FrameworkElement{
 Canvas.SetLeft(v,x);Canvas.SetTop(v,y);v.Width=w;v.Height=h;c.Children.Add(v);return v;
 }
 static Rectangle R(Canvas c,int x,int y,int w,int h,byte a){return Put(c,new Rectangle{Fill=Ink(a)},x,y,w,h);}
 static TextBlock T(Canvas c,string text,int x,int y,int w,int h,double size,byte a=255,bool mono=true){
 var l=Put(c,new TextBlock{Text=text,Foreground=Ink(a),FontFamily=new FontFamily(mono?"Consolas":"Segoe UI"),FontSize=size,TextTrimming=TextTrimming.CharacterEllipsis,IsHitTestVisible=false},x,y,w,h);
 return l;
 }
 static Button B(Canvas c,string text,int x,int y,int w,int h,Action action,int style=0){
 var b=Put(c,new Button{Content=text,Cursor=Cursors.Hand,Foreground=Brushes.White,FontFamily=new FontFamily("Segoe UI"),FontSize=style==2?13:14,FontWeight=FontWeights.SemiBold,BorderThickness=new Thickness(style==2?0:1),BorderBrush=Ink((byte)(style==1?235:88))},x,y,w,h);
 var border=new FrameworkElementFactory(typeof(Border));
 foreach(var prop in new[]{Border.BackgroundProperty,Border.BorderBrushProperty,Border.BorderThicknessProperty})border.SetValue(prop,new TemplateBindingExtension(prop));
 var content=new FrameworkElementFactory(typeof(ContentPresenter));content.SetValue(HorizontalAlignmentProperty,HorizontalAlignment.Center);content.SetValue(VerticalAlignmentProperty,VerticalAlignment.Center);
 border.AppendChild(content);b.Template=new ControlTemplate(typeof(Button)){VisualTree=border};
 Brush baseFill=Ink((byte)(style==1?38:style==2?0:10));b.Background=baseFill;
 b.MouseEnter+=(s,e)=>b.Background=Ink(75);b.MouseLeave+=(s,e)=>b.Background=baseFill;
 b.IsEnabledChanged+=(s,e)=>b.Opacity=b.IsEnabled?1:.45;b.Click+=(s,e)=>action();return b;
 }
 class Meter{
 TextBlock number,rate,spread;
 Rectangle[] bars=new Rectangle[5];
 bool cloud;
 public Meter(Canvas c,string name,int x){
 int y=245;cloud=name=="CLOUDFLARE";
 R(c,x,y,216,139,12);R(c,x,y,216,1,100);
 T(c,name,x+11,y+12,127,24,15).FontWeight=FontWeights.Bold;
 rate=T(c,"—",x+134,y+13,70,24,13,218);rate.TextAlignment=TextAlignment.Right;
 number=T(c,"—",x+10,y+46,134,48,26);
 spread=T(c,"Разброс   —",x+11,y+103,200,25,13,219);
 for(int i=0;i<5;i++){R(c,x+143+13*i,y+48,8,44,22);bars[i]=R(c,x+143+13*i,y+90,8,2,210);}
 }
 public void Set(int[] a,int n){
 int m=Median(a);number.Text=m<0?"—":m+" мс";
 rate.Text=a.Count(v=>v>=0)+" / "+n;
 spread.Text=cloud?"Джиттер   "+(Jitter(a)<0?"—":Jitter(a)+" мс"):"Разброс   "+(a.Count(v=>v>=0)<2?"—":Spread(a)+" мс");
 for(int i=0;i<5;i++){
 var b=bars[i];b.Visibility=i<n?Visibility.Visible:Visibility.Hidden;
 int h=i>=a.Length?1:a[i]<0?44:Math.Min(44,Math.Max(3,a[i]*44/(cloud?300:1200)));
 b.Height=h;Canvas.SetTop(b,337-h);b.Fill=Ink((byte)(i<a.Length&&a[i]>=0?230:65));
 b.ToolTip=i>=a.Length?"Ожидание":a[i]<0?"Ошибка":a[i]+" мс";
 }
 }
 }
 Meter yt,dc,cf;
 Image ascii,mini; static Image Art(Canvas c,int x,int y,int w,int h,int font){
 var img=Put(c,new Image{IsHitTestVisible=false},x,y,w,h);RenderOptions.SetBitmapScalingMode(img,BitmapScalingMode.HighQuality);return img;
 }
 int tick;
 void Frame(){
 if(IsVisible&&WindowState!=WindowState.Minimized){ascii.Source=Girl(tick,false);clock.Text=DateTime.Now.ToString("HH:mm:ss");}
 if(pop.IsVisible)mini.Source=Girl(tick,true);
 tick=(tick+1)%8;
 }
 void OpenWindow(){Show();WindowState=WindowState.Normal;Activate();}
 void RefreshTitle(){
 title.Text=Short(alt);try{build.Text="v"+VersionOf(root);}catch{build.Text="нет папки";}
 }
 void Toggle(){
 try{
 if(File.Exists(startup))File.Delete(startup);
 else{dynamic shell=Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));dynamic link=shell.CreateShortcut(startup);link.TargetPath=helper;link.WorkingDirectory=vault;link.Arguments="/startup";link.Save();}
 auto.Content=AutoLabel();
 }catch(Exception e){MessageBox.Show(e.Message);}
 }
 string AutoLabel(){return (File.Exists(startup)?"[×]":"[ ]")+"  Автозапуск";}
 Watch(){
 Title="happy zapret";WindowStartupLocation=WindowStartupLocation.CenterScreen;
 var c=Surface(this,720,610);var area=SystemParameters.WorkArea;double scale=Math.Min(1,Math.Min((area.Height-10)/610,area.Width/720));Width*=scale;Height*=scale;
 c.MouseLeftButtonDown+=(s,e)=>{if(e.ButtonState==MouseButtonState.Pressed)DragMove();};
 Icon=Imaging.CreateBitmapSourceFromHIcon(System.Drawing.Icon.ExtractAssociatedIcon(Forms.Application.ExecutablePath).Handle,Int32Rect.Empty,BitmapSizeOptions.FromEmptyOptions());Put(c,new Image{Source=Icon},25,9,34,34); T(c,"happy zapret",69,18,160,26,17).FontWeight=FontWeights.Bold;
 build=T(c,"",229,20,115,22,14,187);var choose=B(c,"Выбрать папку…",315,9,152,34,SelectFolder,2);choose.ToolTip="Найти сборку zapret или указать путь вручную"; clock=T(c,"",315,80,92,24,14,213);
 var glass=B(c,GlassLabel(),476,9,119,34,()=>ToggleGlass(),2);glassButton=glass;glass.ToolTip="Переключить размытие, прозрачный или тёмный фон";
 B(c,"─",608,7,40,38,()=>WindowState=WindowState.Minimized,2);B(c,"╳",655,7,40,38,()=>Hide(),2);
 R(c,26,55,668,1,80);
 T(c,"ПРОФИЛЬ   /   HTTPS",28,78,355,22,14,188);
 title=T(c,"",23,95,277,80,65);title.FontWeight=FontWeights.Bold;
 quality=T(c,"Ожидание",28,171,385,36,21,255,false);
 when=T(c,"",29,209,395,22,13,195);
 ascii=Art(c,430,63,258,176,10); foreach(int xx in new[]{417,682})foreach(int yy in new[]{69,211})T(c,"+",xx,yy,12,17,14,164);

 yt=new Meter(c,"YOUTUBE",26);dc=new Meter(c,"DISCORD",252);cf=new Meter(c,"CLOUDFLARE",478);
 R(c,26,395,668,51,13);
 T(c,"TGWSPROXY",42,405,126,22,15).FontWeight=FontWeights.Bold;
 tgVersion=T(c,"",42,425,300,20,12,215);
 tgStatus=T(c,"Ожидание",249,411,340,26,14,255,false);
 tgButton=B(c,"Релизы ↗",581,401,106,38,()=>Process.Start(releases),2);
 detail=T(c,"Готов к проверке",26,458,593,25,15,255,false);
 percent=T(c,"—",625,461,68,22,15);percent.TextAlignment=TextAlignment.Right;
 R(c,26,494,668,3,44);bar=R(c,26,494,0,3,248);
 go=B(c,"Проверить сейчас",26,515,212,42,()=>Job("check"),1);
 scan=B(c,"Подобрать ALT",250,515,170,42,()=>Job("scan"));AddEye(c);
 update=B(c,"Обновления",482,515,212,42,()=>UpdatePanel().ShowDialog());
 stop=B(c,"Отменить",250,515,220,42,()=>{File.WriteAllText(cancel,"cancel");stop.Content="Отменяю…";});stop.Visibility=Visibility.Hidden;
 auto=B(c,AutoLabel(),15,563,141,39,Toggle,2);
 B(c,"Журнал ↗",175,563,95,39,()=>Process.Start("notepad.exe","\""+log+"\""),2);
 B(c,"Папка zapret ↗",295,563,142,39,()=>Process.Start("explorer.exe","\""+root+"\""),2);
 clean=B(c,"Убрать старые сборки",502,563,202,39,()=>Job("clean"),2);
 RefreshTitle();
 pop.ShowInTaskbar=false;pop.ShowActivated=false;pop.Topmost=true;
 var p=Surface(pop,418,210);p.Cursor=Cursors.Hand;
 Put(p,new Image{Source=Icon},16,7,28,28); T(p,"happy zapret",53,14,180,24,15);pp=T(p,"",309,15,58,22,14);pp.TextAlignment=TextAlignment.Right;
 B(p,"╳",375,4,36,34,()=>pop.Hide(),2);
 pgrade=T(p,"",17,44,263,29,18,255,false);mini=Art(p,290,39,122,88,8);
 pm=T(p,"",18,74,275,55,13);tgPop=T(p,"TGWS  ·  Ожидание",18,131,388,21,13);pt=T(p,"",18,159,385,27,14,248,false);
 R(p,18,192,382,3,60);line=R(p,18,192,0,3,255);
 p.MouseLeftButtonUp+=(s,e)=>{OpenWindow();pop.Hide();};
 hide.Tick+=(s,e)=>{hide.Stop();pop.Hide();};
 tray.Icon=System.Drawing.Icon.ExtractAssociatedIcon(Forms.Application.ExecutablePath);tray.Text=Title;tray.Visible=true;tray.DoubleClick+=(s,e)=>OpenWindow();
 var menu=new Forms.ContextMenuStrip();menu.Items.Add("Открыть",null,(s,e)=>OpenWindow());menu.Items.Add("Проверить",null,(s,e)=>Job("check"));menu.Items.Add("Подобрать ALT",null,(s,e)=>Job("scan"));menu.Items.Add("Выход",null,(s,e)=>{if(busy){OpenWindow();return;}exit=true;app.Shutdown();});tray.ContextMenuStrip=menu;
 Closing+=(s,e)=>{if(!exit){e.Cancel=true;Hide();}};
 int ticks=0;
 poll.Tick+=(s,e)=>{if(show.WaitOne(0))OpenWindow();IdleTick();if(waiting&&!busy&&++ticks%10==0&&!External(root)){waiting=false;Job("check");}
 if(!waiting&&++ticks%34==0&&!busy){try{var prev=alt;Detect();RefreshTitle();if(prev!=alt)Reset();}catch{}}};poll.Start();
 anim.Tick+=(s,e)=>Frame();IsVisibleChanged+=(s,e)=>AnimationState();pop.IsVisibleChanged+=(s,e)=>AnimationState();StateChanged+=(s,e)=>AnimationState();Reset();
 }
 string last="";
 void Reset(){last=data="";quality.Text="Ожидание";when.Text="";pm.Text="";pgrade.Text=Short(alt);yt.Set(new int[0],5);dc.Set(new int[0],5);cf.Set(new int[0],5);}
 static int[] Parse(string v){return v.Split(new[]{','},StringSplitOptions.RemoveEmptyEntries).Select(int.Parse).ToArray();}
 static string Row(string name,int[] a,int n){
 int m=Median(a);return name.PadRight(11)+(m<0?"—":m.ToString()).PadLeft(4)+" мс "+(name=="Cloudflare"?"J ":"Δ ")+(name=="Cloudflare"?(Jitter(a)<0?"—":Jitter(a).ToString()):(a.Count(x=>x>=0)<2?"—":Spread(a).ToString())).PadLeft(4)+"  "+a.Count(x=>x>=0)+"/"+n;}
 void Paint(string msg,int n,string snapshot){
 RefreshTitle();if(msg.StartsWith("Подбор ")){Reset();pgrade.Text="Подбор ALT";}detail.Text=pt.Text=msg;detail.ToolTip=pt.ToolTip=msg;
 if(!String.IsNullOrEmpty(snapshot)){
 string[] f=snapshot.Split('|');
 if(f.Length>=4){
 int k=int.Parse(f[1]);var y=Parse(f[2]);var d=Parse(f[3]);var z=f.Length>4?Parse(f[4]):new int[0];
 if(f[0]==Short(alt)||busy){
 title.Text=f[0];yt.Set(y,k);dc.Set(d,k);cf.Set(z,k);
 string g=y.Length==k?Grade(y,d):"Замер "+Math.Min(k,y.Length+1)+" / "+k;
 if(y.Length==k&&!y.Contains(-1)&&!d.Contains(-1)&&z.Length==k){
 if(z.Contains(-1))g="Сбои Cloudflare";
 else if(Jitter(z)>40)g="Cloudflare · высокий джиттер";
 else if(Median(z)>200)g="Cloudflare · высокая задержка";
 }
 if(!restoring&&n==100&&y.Length==k&&d.Length==k&&z.Length==k&&msg.StartsWith(f[0]+" работает")){
 try{File.WriteAllLines(LastMeasurement,new[]{root,msg,snapshot});}catch(IOException){}catch(UnauthorizedAccessException){}
 }
 quality.Text=g;pgrade.Text=f[0]+"   /   "+g;
 pm.Text=Row("YouTube",y,k)+"\n"+Row("Discord",d,k)+"\n"+Row("Cloudflare",z,k);
 if(snapshot!=last){when.Text="Медиана HTTPS   /   "+DateTime.Now.ToString("HH:mm:ss");last=snapshot;}
 }
 }}
 if(n<0&&last.Length>0&&!last.StartsWith(Short(alt)+"|"))Reset();
 if(n<0){quality.Text="Проверка прервана";pgrade.Text=Short(alt)+"   /   Ошибка";}
 percent.Text=pp.Text=n<0?"[ ! ]":n+"%";
 bar.Width=n<0?668:6.68*n;line.Width=n<0?382:3.82*n;
 var a=SystemParameters.WorkArea;pop.Left=a.Right-pop.Width-18;pop.Top=a.Bottom-pop.Height-18;
 hide.Stop();if(restoring)return;if(!pop.IsVisible)pop.Show();if(!busy&&(n==100||n<0))hide.Start();
 }
 void Post(string msg,int n,string snapshot){Dispatcher.BeginInvoke((Action)(()=>Paint(msg,n,snapshot)));}
 async void Job(string job){
 if(busy)return;
 if(job!="latest"&&job!="clean"){
 if(External(root)){WaitForZapret();return;}
 waiting=false;
 }
 bool compare=job=="compare",pick=job.StartsWith("pick:");
 var oldTable=File.GetLastWriteTimeUtc(TableFile());bool showRows=false;
 if(compare&&MessageBox.Show(this,"Проверить все ALT и открыть таблицу? Связь может прерываться. До вашего выбора вернётся текущий профиль.","Сравнить ALT",MessageBoxButton.YesNo)!=MessageBoxResult.Yes)return;
 if(job=="scan"&&!IsVisible)OpenWindow();
 if(job=="scan"&&MessageBox.Show(this,"Во время подбора связь может прерываться. Начать проверку всех ALT?","happy zapret",MessageBoxButton.YesNo)!=MessageBoxResult.Yes)return;
 if(job=="clean"&&MessageBox.Show(this,"Переместить в корзину предыдущие сборки, скачанные приложением? Текущая сборка, исходная папка и папки с hosts останутся.","happy zapret",MessageBoxButton.YesNo)!=MessageBoxResult.Yes)return;
 busy=true;eye.IsEnabled=false;go.IsEnabled=update.IsEnabled=clean.IsEnabled=false;
 if(compare||pick||job=="scan"||job=="check"){eye.Visibility=Visibility.Hidden;Reset();stop.Content="Отменить";stop.Visibility=Visibility.Visible;scan.Visibility=Visibility.Hidden;}
 var tg=job=="clean"?Task.FromResult(0):(Task)Telegram(job=="check"||job=="scan");
 try{
 File.Delete(cancel);
 if(job=="latest"){
 if(await Task.Run(()=>Latest())){
 Report("Доступна версия "+latest,100);
 if(MessageBox.Show(this,"Скачать zapret "+latest+" с GitHub, установить и проверить?","happy zapret",MessageBoxButton.YesNo)==MessageBoxResult.Yes)await Task.Run(()=>Elevate("update"));
 }else Report("Установлена актуальная версия "+VersionOf(root),100);
 }else if(job=="clean")await Task.Run(()=>{if(Installed())Scheduled("clean");else Cleanup();});
 else if(compare||pick){
 await Task.Run(()=>RunSelection(compare?"compare":job.Substring(5)));
 showRows=compare&&File.GetLastWriteTimeUtc(TableFile())!=oldTable;
 }
 else if(job=="scan")await Task.Run(()=>Elevate(job));
 else await Task.Run(()=>RunJob(job));
 }catch(Exception ex){Report(ex.Message,-1);}
 await tg;
 {busy=false;eye.Visibility=Visibility.Visible;eye.IsEnabled=true;go.IsEnabled=update.IsEnabled=clean.IsEnabled=true;stop.Visibility=Visibility.Hidden;scan.Visibility=Visibility.Visible;RefreshTitle();hide.Stop();hide.Start();}
 if(showRows){try{ShowComparison();}catch(Exception err){Report(err.Message,-1);}}
 }
 [STAThread]static int Main(string[] args){
 ServicePointManager.SecurityProtocol=SecurityProtocolType.Tls12;
 if(args.Length==2&&args[0]=="/fixed")return FixedJob(args[1]); Directory.CreateDirectory(home);LoadState();if(args.Length==2&&args[0]=="/import")return Import(args[1]);
 if(args.Length>0&&args[0]=="/setup")return Install(args.Length==2?args[1]:null);
 bool autoStart=args.Contains("/startup",StringComparer.OrdinalIgnoreCase);
 if(!Same(Forms.Application.ExecutablePath,helper)||!Installed()||CurrentCopy()==null){
 if(autoStart)return 1;
 return Installer();
 }
 bool first;show=new EventWaitHandle(false,EventResetMode.AutoReset,@"Local\ZapretWatchOpen_"+Environment.UserName,out first);
 if(!first){if(!autoStart)show.Set();return 0;}
 ProtectedState();
 if(File.Exists(Path.Combine(home,"legacy-proxy.enabled")))LegacyProxy();

 app=new Application{ShutdownMode=ShutdownMode.OnExplicitShutdown};
 bool resumed=StopIdle();
 ui=new Watch();
 if(!autoStart&&!args.Contains("/traycheck"))ui.OpenWindow();
 ui.Dispatcher.BeginInvoke((Action)(async ()=>{if(autoStart){ui.starting=true;ui.detail.Text="Ожидаю сеть перед проверкой…";await Task.Delay(7500);for(int i=0;i<20&&!System.Net.NetworkInformation.NetworkInterface.GetIsNetworkAvailable();i++)await Task.Delay(1500);ui.starting=false;if(ui.detail.Text!="Ожидаю сеть перед проверкой…")return;}
 if(args.Contains("/trayscan"))ui.Job("scan");
 else if(!autoStart&&!args.Contains("/traycheck")&&(resumed||args.Contains("/trayopen"))&&ui.RestoreLast())return;
 else ui.Job("check");}));
 app.Run();ui.tray.Dispose();return 0;
 }
}









