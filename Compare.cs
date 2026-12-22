using System;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Shapes;
partial class Watch {
 static string TableFile(){return System.IO.Path.Combine(vault,"comparison.txt");}
 static string Signal(string mode){return @"Local\HappyZapretMode-"+Sid()+"-"+mode;}
 static bool Requested(string mode){
 EventWaitHandle h;
 if(!EventWaitHandle.TryOpenExisting(Signal(mode),out h))return false;
 using(h)return h.WaitOne(0);
 }
 static void DispatchScan(){
 if(fixedMode){
 if(Requested("compare")){Scan(true);return;}
 foreach(var candidate in Choices())if(Requested(Short(candidate))){ApplyAlt(candidate);return;}
 }
 Scan();
 }
 static void ApplyAlt(string name){
 if(!Choices().Contains(name))throw new Exception("Профиль недоступен");
 var old=alt;bool ok=false;
 try{
 Report("Включаю "+Short(name),3);
 if(name!=alt||Active()==null){Stop();StartAlt(name);}
 Test(8,17);CheckCancel();
 if(Active()==null)throw new Exception("Не удалось запустить "+Short(name));
 Save();ok=true;
 var f=data.Split('|');
 Report(Short(name)+" выбран вручную"+(f.Skip(2).Any(x=>x.Contains("-1"))?" · есть сбои":""),100);
 }finally{if(!ok){Stop();StartAlt(old);Save();}}
 }
 static void RunSelection(string mode){
 if(mode!="compare"&&!Choices().Any(x=>Short(x)==mode))throw new Exception("Неизвестный ALT");
 bool fresh;
 using(var signal=new EventWaitHandle(true,EventResetMode.AutoReset,Signal(mode),out fresh)){
 if(!fresh)throw new Exception("Подбор уже выполняется");
 Elevate("scan");
 if(signal.WaitOne(0))throw new Exception("Модуль подбора не принял запрос");
 }
 }
 class Sample{
 public string name,raw;public int[] y,d,c;public int score;
 public static Sample Read(string line){
 var f=line.Split('|');var row=new Sample{name=f[0],raw=line,score=-1};
 if(f.Length==5){
 row.y=Parse(f[2]);row.d=Parse(f[3]);row.c=Parse(f[4]);
 if(row.y.Length!=3||row.d.Length!=3||row.c.Length!=3)throw new InvalidDataException();
 row.score=Score(row.y,row.d,row.c);
 }
 return row;
 }
 public static string Times(int[] a){
 return a==null?"—":String.Join("  ",a.Select(x=>x<0?"×":x.ToString()));
 }
 public static string Value(int[] a){return a==null||Median(a)<0?"—":Median(a).ToString();}
 }
 Button eye;
 void AddEye(Canvas c){
 eye=B(c,"",426,515,44,42,()=>Job("compare"));
 eye.ToolTip="Проверить все ALT и выбрать вручную";
 System.Windows.Automation.AutomationProperties.SetName(eye,"Сравнить ALT и выбрать вручную");
 eye.Content=new System.Windows.Shapes.Path{Data=Geometry.Parse("M1,10 Q12,-5 23,10 Q12,25 1,10 Z M15.5,10 A3.5,3.5 0 1 1 8.5,10 A3.5,3.5 0 1 1 15.5,10"),Stroke=Brushes.White,StrokeThickness=1.6};
 }
 Window Comparison(string[] lines,Action<string> choose){
 var rows=lines.Select(Sample.Read).OrderBy(a=>a.score<0?int.MaxValue:a.score).ToArray();
 var w=new Window{Title="happy zapret · Сравнение ALT",WindowStartupLocation=WindowStartupLocation.CenterScreen,ShowInTaskbar=false,Icon=Icon};
 var canvas=Surface(w,850,672);canvas.Background=new SolidColorBrush(Color.FromArgb(230,12,12,14));
 var area=SystemParameters.WorkArea;double scale=Math.Min(1,Math.Min((area.Height-10)/672,area.Width/850));w.Width*=scale;w.Height*=scale;
 canvas.MouseLeftButtonDown+=(s,e)=>{if(e.ButtonState==MouseButtonState.Pressed)w.DragMove();};
 w.KeyDown+=(s,e)=>{if(e.Key==Key.Escape)w.Close();};
 T(canvas,"Сравнение ALT",24,15,320,36,23,255,false).FontWeight=FontWeights.SemiBold;
 T(canvas,"Активен "+Short(alt),570,24,195,24,15,230).TextAlignment=TextAlignment.Right;
 B(canvas,"╳",793,10,40,40,()=>w.Close(),2);
 T(canvas,"Медианы в мс. Наведите на строку, чтобы увидеть все три замера каждого сервиса.",25,55,805,26,15,219,false);
 int[] xx={16,122,234,342,465,577,673};
 string[] heads={"Профиль","YouTube","Discord","Cloudflare","Джиттер","Балл","Выбор"};
 for(int i=0;i<7;i++)T(canvas,heads[i],xx[i]+10,95,124,23,14,192);
 var list=new Canvas{Width=814,Height=rows.Length*34};
 Put(canvas,new ScrollViewer{Content=list,VerticalScrollBarVisibility=ScrollBarVisibility.Auto,HorizontalScrollBarVisibility=ScrollBarVisibility.Disabled},16,120,818,476);
 for(int i=0;i<rows.Length;i++){
 var a=rows[i];int y=34*i;bool current=a.name==Short(alt);
 var strip=R(list,0,y,797,33,(byte)(i==0&&a.score>=0?36:i%2==0?17:7));
 string info=a.y==null?"Не запустился":"YouTube      "+Sample.Times(a.y)+"\nDiscord      "+Sample.Times(a.d)+"\nCloudflare   "+Sample.Times(a.c)+"\n×  ошибка запроса";
 strip.ToolTip=new TextBlock{Text=info,FontFamily=new FontFamily("Consolas"),FontSize=14};
 ToolTipService.SetInitialShowDelay(strip,120);
 var values=new[]{a.name+(current?"  •":""),Sample.Value(a.y),Sample.Value(a.d),Sample.Value(a.c),a.c==null||Jitter(a.c)<0?"—":Jitter(a.c).ToString(),a.score<0?"—":a.score.ToString()};
 for(int j=0;j<6;j++){
 int[] v=j==1?a.y:j==2?a.d:j==3?a.c:null;
 var cell=T(list,values[j]+(v!=null&&v.Contains(-1)?" !":""),xx[j]-6,y+8,93,22,15);
 if(i==0&&a.score>=0)cell.FontWeight=FontWeights.Bold;
 }
 var pick=B(list,current?"Активен":a.y==null?"Не запущен":"Выбрать",656,y+2,138,29,()=>{choose(a.name);w.Close();},i==0&&a.score>=0?1:2);
 pick.IsEnabled=!current&&a.y!=null;
 }
 T(canvas,"Меньше балл — лучше.   !  Есть ошибки.   —  Нет данных или ALT исключён из автоподбора.",24,605,808,25,13,205,false);
 T(canvas,"При закрытии останется "+Short(alt),24,636,505,25,14,235,false);
 B(canvas,"Оставить "+Short(alt),640,628,184,34,()=>w.Close());
 return w;
 }
 void ShowComparison(){
 string choice=null;
 var w=Comparison(File.ReadAllLines(TableFile()),s=>choice=s);
 if(IsVisible)w.Owner=this;
 pop.Hide();w.ShowDialog();
 if(choice!=null)Job("pick:"+choice);
 }
}
