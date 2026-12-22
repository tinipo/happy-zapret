using System;
using System.IO;
using System.Linq;
using System.Diagnostics;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using System.Windows.Interop;
using System.Windows.Input;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using System.Threading.Tasks;
using System.Threading;
using Forms=System.Windows.Forms;
using Path=System.IO.Path;

partial class Watch {
 static string CurrentCopy(){
 try{
 if(!Installed())return null;
 var lines=File.ReadAllLines(Path.Combine(vault,"active.txt"));
 string dir=Path.GetFullPath(lines[0]);
 return dir.StartsWith(vault+@"\",StringComparison.OrdinalIgnoreCase)&&ValidFolder(dir)&&!Linked(dir)?dir:null;
 }catch{return null;}
 }
 static bool External(string dir){
 var procs=Process.GetProcessesByName("winws2");
 return Process.GetProcessesByName("winws").Length>0||procs.Length>1||
 (procs.Length==1&&!Same(RunningFolder(),dir));
 }
 static string Plan(bool exists,bool valid,bool upgrade){
 return !exists?"Установить":valid&&upgrade?"Обновить":"Восстановить";
 }
 static string StartupLink(){return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Startup),"happy zapret.lnk");}
 static void Links(bool start){
 Shortcut(Environment.SpecialFolder.Desktop,"");Shortcut(Environment.SpecialFolder.Programs,"");
 if(start)Shortcut(Environment.SpecialFolder.Startup,"/startup");
 else if(File.Exists(StartupLink()))File.Delete(StartupLink());
 }
 static void ClosePreviousUI(){
 foreach(var proc in Process.GetProcessesByName("happy zapret")){
 using(proc)try{
 if(proc.Id!=Process.GetCurrentProcess().Id&&proc.SessionId==Process.GetCurrentProcess().SessionId&&
 Same(proc.MainModule.FileName,helper)){proc.Kill();proc.WaitForExit(3000);}
 }catch(InvalidOperationException){}catch(System.ComponentModel.Win32Exception){}
 }
 }
 static int Installer(){
 if(!Environment.Is64BitOperatingSystem)return 1;
 bool newSetup;
 using(var gate=new Mutex(true,@"Local\HappyZapretInstaller-"+Sid(),out newSetup)){
 if(!newSetup)return 0;
 var w=new Wizard();
 w.ShowDialog();return w.completed?0:1;
 }}

 class Wizard:Window {
 public bool completed;
 public Canvas page;
 readonly TextBlock head,subtitle,sourceLabel,sourcePath,note,msg;
 readonly Button choose,install,tg,autorun,close;
 readonly System.Windows.Shapes.Rectangle progress;
 readonly DispatcherTimer timer=new DispatcherTimer{Interval=TimeSpan.FromMilliseconds(100)};
 string current,selected,mode;
 string[] candidates;
 bool working,proxy,start;
 int tick;
 public Wizard(){
 Title="happy zapret · Установка";WindowStartupLocation=WindowStartupLocation.CenterScreen;
 var c=page=Surface(this,660,534);
 var area=SystemParameters.WorkArea;double scale=Math.Min(1,Math.Min((area.Height-8)/534,area.Width/660));Width*=scale;Height*=scale;
 c.Background=new SolidColorBrush(Color.FromArgb(188,8,8,11));
 c.MouseLeftButtonDown+=(s,e)=>{if(e.ButtonState==MouseButtonState.Pressed)DragMove();};
 Icon=Imaging.CreateBitmapSourceFromHIcon(System.Drawing.Icon.ExtractAssociatedIcon(Forms.Application.ExecutablePath).Handle,Int32Rect.Empty,BitmapSizeOptions.FromEmptyOptions());
 Put(c,new Image{Source=Icon},24,11,32,32);
 T(c,"happy zapret",67,18,173,26,17).FontWeight=FontWeights.Bold;
 T(c,"SETUP   /   1.2",434,20,155,25,14,192);
 close=B(c,"╳",600,7,40,40,()=>Close(),2);R(c,26,55,608,1,80);
 head=T(c,"Подготовка",24,81,403,54,32,255,false);head.FontWeight=FontWeights.SemiBold;
 subtitle=T(c,"Ищу установленную сборку…",27,142,393,70,15,212,false);
 subtitle.TextWrapping=TextWrapping.Wrap;
 var art=Art(c,437,63,183,146,10);art.Source=Girl(0,false);
 foreach(int xx in new[]{424,624})foreach(int yy in new[]{68,186})T(c,"+",xx,yy,12,17,14,180);
 timer.Tick+=(s,e)=>{tick=(tick+1)%8;art.Source=Girl(tick,false);};timer.Start();
 Closed+=(s,e)=>timer.Stop();Closing+=(s,e)=>{if(working)e.Cancel=true;};
 R(c,26,216,608,69,18);sourceLabel=T(c,"ZAPRET",39,225,440,20,14);
 sourcePath=T(c,"",39,249,440,25,14,220,false);sourcePath.IsHitTestVisible=true;
 choose=B(c,"Изменить…",495,231,124,39,Change);
 autorun=B(c,"",26,299,295,41,()=>{start=!start;Options();});
 tg=B(c,"",331,299,303,41,()=>{proxy=!proxy;Options();});
 note=T(c,"",27,353,605,51,14,213,false);note.TextWrapping=TextWrapping.Wrap;
 msg=T(c,"",27,404,607,48,14,255,false);msg.TextWrapping=TextWrapping.Wrap;msg.IsHitTestVisible=true;
 R(c,26,453,608,3,68);progress=R(c,26,453,0,3,250);

 T(c,"WINDOWS x64",27,486,175,25,14,176);
 install=B(c,"Подготовка…",259,470,375,46,Begin,1);
 Enable(false);
 Loaded+=async(s,e)=>{
 try{await Task.Run(()=>Find());Display();}catch(Exception err){Message(err.Message,0);}
 };
 }
 void Enable(bool value){choose.IsEnabled=autorun.IsEnabled=install.IsEnabled=value;tg.IsEnabled=value&&!HaveProxy();}
 static bool HaveProxy(){return File.Exists(tgPath)||Process.GetProcessesByName("TgWsProxy_windows").Length>0;}
 void Options(){
 autorun.Content=(start?"[×]  ":"[ ]  ")+"Запускать при входе";
 tg.Content=HaveProxy()?"[+]  TGWSProxy уже есть":(proxy?"[×]  ":"[ ]  ")+"Добавить TGWSProxy";
 }
 public void Find(){
 current=CurrentCopy();
 candidates=Discover(new[]{current}.Concat(Locations()));
 selected=current??candidates.FirstOrDefault();
 mode=Plan(Directory.Exists(vault),current!=null,NeedsUpgrade());
 start=Installed()?File.Exists(StartupLink()):true;
 }
 public void Display(){
 head.Text=mode=="Восстановить"?"Восстановление":mode+" happy zapret";
 subtitle.Text=current!=null?"Сохраним профиль и настройки. Обновится только приложение и его ярлыки.":Directory.Exists(vault)?"Нашли старую установку. Сохраним её файлы и настроим рабочую копию.":"Проверка соединения, сравнение ALT и запуск из трея.";
 bool keep=current!=null&&Same(selected,current);
 if(current!=null&&!keep)subtitle.Text="Создадим отдельную копию выбранной сборки. Прежняя останется на диске.";
 sourceLabel.Text=selected==null?"ZAPRET   /   GITHUB":keep?"ZAPRET   /   ТЕКУЩАЯ СБОРКА":"ZAPRET   /   ЛОКАЛЬНАЯ СБОРКА";
 sourcePath.Text=selected??"Скачать zapret 2.0.0 от Flowseal";
 sourcePath.ToolTip=sourcePath.Text;
 note.Text="Установка в Program Files. Windows запросит права для настройки двух задач запуска и подбора ALT.";
 string hint=External(keep?current:"")?"Работающий zapret останется включён. Смена сборки произойдёт после его закрытия.":keep?"Активный профиль продолжит работать.":selected!=null?"Проверьте источник. Скрипты выбранной сборки получат права администратора.":"Перед установкой проверим контрольную сумму загрузки.";
 Message(hint,0);Options();install.Content=mode+"   →";Enable(true);
 }
 void Change(){
 var overlay=new Popup{PlacementTarget=choose,Placement=PlacementMode.Bottom,StaysOpen=false,HorizontalOffset=-469,VerticalOffset=6};
 var list=new StackPanel{Width=606,Background=new SolidColorBrush(Color.FromRgb(22,22,25))};
 Action<string,Action> add=(title,click)=>{
 var row=new Canvas{Width=606,Height=41};
 var item=B(row,title,0,0,606,41,()=>{overlay.IsOpen=false;click();},2);
 item.Content=new TextBlock{Text=title,Width=575,TextTrimming=TextTrimming.CharacterEllipsis};
 item.ToolTip=title;
 list.Children.Add(row);
 };
 add("Обзор…    /    Выбрать папку на компьютере",()=>{
 using(var picker=new Forms.FolderBrowserDialog{Description="Папка zapret или bin",ShowNewFolderButton=false}){
 if(picker.ShowDialog()!=Forms.DialogResult.OK)return;
 var dir=Normalize(picker.SelectedPath);
 if(!ValidFolder(dir)){Message("В этой папке нет полной сборки zapret с winws2.exe. Предыдущий выбор сохранён.",0);return;}
 selected=dir;Display();
 }});
 add("Скачать zapret 2.0.0    /    GitHub",()=>{selected=null;Display();});
 foreach(var dir in candidates){var choice=dir;add((Same(dir,current)?"[активная]   ":"")+dir,()=>{selected=choice;Display();});}
 overlay.Child=new Border{BorderBrush=Ink(120),BorderThickness=new Thickness(1),Child=new ScrollViewer{MaxHeight=205,Content=list,VerticalScrollBarVisibility=ScrollBarVisibility.Auto}};
 overlay.IsOpen=true;
 }
 void Message(string value,int n){msg.Text=value;msg.ToolTip=value;progress.Width=n*6.08;}
 async void Begin(){
 if(working)return;
 if(completed){try{Process.Start(new ProcessStartInfo(helper){UseShellExecute=true,WorkingDirectory=vault});Close();}catch(Exception err){Message(err.Message,100);}return;}
 working=true;close.IsEnabled=false;Enable(false);
 try{
 install.Content="Подготовка…";
 if(selected==null){Message("Скачиваю zapret и проверяю SHA-256…",12);await Task.Run(()=>DownloadZap());}
 string warn="";
 if(proxy&&!HaveProxy()){
 Message("Загружаю TGWSProxy…",36);
 try{await Task.Run(()=>DownloadTG());}catch{warn="TGWSProxy не загрузился. Остальные компоненты установлены.";}
 }
 Message("Настраиваю задачи Windows. Если идёт подбор ALT, дождусь его завершения…",60);
 install.Content="Установка…";
 string arg=selected==null?"":Same(selected,current)?" /keep":" \""+selected+"\"";
 int code=await Task.Run(()=>{
 using(var proc=Process.Start(new ProcessStartInfo(Forms.Application.ExecutablePath,"/setup"+arg){UseShellExecute=true,Verb="runas",WorkingDirectory=Environment.SystemDirectory})){
 proc.WaitForExit();return proc.ExitCode;
 }});
 if(code!=0)throw new IOException(InstallReason(code));
 current=selected=CurrentCopy();
 Message("Создаю ярлыки…",90);
 if(!File.Exists(tgPath)&&HaveProxy())File.WriteAllText(Path.Combine(home,"legacy-proxy.enabled"),"");
 Links(start);
 completed=true;head.Text="Всё готово";subtitle.Text="Ярлыки добавлены на рабочий стол и в меню «Пуск».";
 sourcePath.Text=CurrentCopy();sourcePath.ToolTip=sourcePath.Text;sourceLabel.Text="ZAPRET   /   РАБОЧАЯ КОПИЯ";
 note.Text=External(CurrentCopy())?"Запущен другой zapret. Приложение дождётся его закрытия, не прерывая соединение.":"Настройки можно изменить в главном окне.";
 Message(warn==""?"happy zapret 1.2 установлен":warn,100);
 install.Content="Открыть happy zapret   →";install.IsEnabled=true;
 }catch(Exception e){
 install.Content="Повторить   →";Enable(true);Message(e is System.ComponentModel.Win32Exception&&((System.ComponentModel.Win32Exception)e).NativeErrorCode==1223?"Установка отменена в окне Windows.":e.Message,0);
 }finally{working=false;close.IsEnabled=true;}
 }
 }
}
