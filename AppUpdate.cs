using System;
using System.IO;
using System.Diagnostics;
using System.Linq;
using System.Security.Cryptography;
using System.Text.RegularExpressions;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Web.Script.Serialization;
using Path=System.IO.Path;

partial class Watch {
 const string Repo="tinipo/happy-zapret",SetupName="happy-zapret-setup.exe";
 const string ReleasePage="https://github.com/"+Repo+"/releases/latest";
 static readonly string Programs=Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
 static readonly string Gh=Path.Combine(Programs,@"GitHub CLI\gh.exe");
 static readonly string GitExe=Path.Combine(Programs,@"Git\cmd\git.exe");
 static readonly Version Self=typeof(Watch).Assembly.GetName().Version;
 static Version TagVersion(string tag){
    Version v;
    if(!Regex.IsMatch(tag??"",@"\Av[0-9]+\.[0-9]+(\.[0-9]+)?\z")||!Version.TryParse(tag.Substring(1),out v))return null;
    return new Version(v.Major,v.Minor,Math.Max(v.Build,0),0);
 }
 static string ToolOutput(string tool,string args){
    var cfg=new ProcessStartInfo(tool,args){UseShellExecute=false,CreateNoWindow=true,RedirectStandardOutput=true,WorkingDirectory=vault};
    cfg.EnvironmentVariables["GH_PROMPT_DISABLED"]="1";
    cfg.EnvironmentVariables["GIT_TERMINAL_PROMPT"]="0";
    cfg.EnvironmentVariables["GCM_INTERACTIVE"]="never";
    using(var p=Process.Start(cfg)){
        var read=p.StandardOutput.ReadToEndAsync();
        if(!p.WaitForExit(30000)){p.Kill();throw new Exception("GitHub не ответил за 30 секунд.");}
        if(p.ExitCode!=0||!read.Wait(2000))throw new Exception("Нет связи или доступа. Войдите в GitHub либо выберите файл.");
        return read.Result;
    }
 }
 static Release CheckSelf(){
    if(File.Exists(Gh)){
        try{
            var json=ToolOutput(Gh,"api --hostname github.com repos/"+Repo+"/releases/latest");
            var r=new JavaScriptSerializer().Deserialize<Release>(json);
            if(TagVersion(r.tag_name)!=null)return r;
        }catch{if(!File.Exists(GitExe))throw;}
    }
    if(!File.Exists(GitExe))throw new Exception("Для проверки нужен Git или GitHub CLI с доступом к репозиторию. Можно установить из файла.");
    var tags=ToolOutput(GitExe,"ls-remote --tags --refs https://github.com/"+Repo+".git");
    var tag=tags.Split('\n').Select(x=>x.Trim().Split('\t').Last()).Where(x=>x.StartsWith("refs/tags/"))
        .Select(x=>x.Substring(10)).Where(x=>TagVersion(x)!=null).OrderByDescending(TagVersion).FirstOrDefault();
    if(tag==null)throw new Exception("Версии не найдены.");
    return new Release{tag_name=tag};
 }
 static bool ValidDigest(string hash){
    return Regex.IsMatch(hash??"",@"\A[0-9a-fA-F]{64}\z");
 }
 static Version VerifySetup(string file,string expected){
    if(!ValidDigest(expected))throw new Exception("Вставьте SHA-256 установщика из описания релиза (64 символа).");
    using(var input=File.OpenRead(file))
    using(var sha=SHA256.Create()){
        string digest=BitConverter.ToString(sha.ComputeHash(input)).Replace("-","");
        if(!digest.Equals(expected,StringComparison.OrdinalIgnoreCase))throw new Exception("SHA-256 не совпадает. Запуск отменён.");
        var info=FileVersionInfo.GetVersionInfo(file);
        var v=new Version(info.FileMajorPart,info.FileMinorPart,info.FileBuildPart,info.FilePrivatePart);
        if(info.FileDescription!="happy zapret"||v<=Self)throw new Exception("Выберите установщик более новой версии happy zapret.");
        return v;
    }
 }
 Window UpdatePanel(){
    var w=new Window{Owner=this,Title="Обновления",ShowInTaskbar=false,WindowStartupLocation=WindowStartupLocation.CenterOwner,Icon=Icon};
    var c=Surface(w,580,420);
    var area=SystemParameters.WorkArea;
    double scale=Math.Min(1,Math.Min((area.Height-10)/420,area.Width/580));w.Width*=scale;w.Height*=scale;
    c.MouseLeftButtonDown+=(s,e)=>{if(e.LeftButton==System.Windows.Input.MouseButtonState.Pressed)w.DragMove();};
    T(c,"ОБНОВЛЕНИЯ",24,19,250,24,16);
    B(c,"╳",520,6,44,40,w.Close,2);
    R(c,24,55,532,1,80);
    T(c,"happy zapret   /   v"+Self.ToString(Self.Build==0?2:3),24,75,440,30,19);
    var label=T(c,"Приватный репозиторий. Для проверки нужен доступ через Git или GitHub CLI.",24,111,532,48,14,223,false);
    label.TextWrapping=TextWrapping.Wrap;
    var check=B(c,"Проверить версию",24,166,256,40,()=>{},1);
    B(c,"Релизы на GitHub ↗",292,166,264,40,()=>{try{Process.Start(ReleasePage);}catch(Exception e){label.Text=e.Message;}});
    T(c,"SHA-256  /  для установки из файла",24,229,520,24,13,210);
    var box=Put(c,new TextBox{FontFamily=new FontFamily("Consolas"),FontSize=12,Foreground=Brushes.White,CaretBrush=Brushes.White,Background=Ink(14),BorderBrush=Ink(95),Padding=new Thickness(7),VerticalContentAlignment=VerticalAlignment.Center},24,256,352,40);
    var local=B(c,"Выбрать файл…",388,256,168,40,()=>{});
    R(c,24,321,532,1,80);
    T(c,"zapret  /  TGWSProxy",24,358,265,24,16);
    B(c,"Проверить компоненты",292,345,264,42,()=>{w.Close();Job("latest");});
    string tag=null,hash=null;
    Action<string,string> launch=(file,digest)=>{
        var v=VerifySetup(file,digest);
        if(tag!=null&&digest==hash&&v!=TagVersion(tag))throw new Exception("Версия не совпадает с релизом.");
        if(MessageBox.Show(w,"Открыть установщик happy zapret "+v.ToString(3)+"?","SHA-256 совпадает",MessageBoxButton.YesNo)==MessageBoxResult.Yes){
            Process.Start(new ProcessStartInfo(file){UseShellExecute=false,WorkingDirectory=vault});
            w.Close();
        }
    };
    local.Click+=(s,e)=>{
        try{
            if(!ValidDigest(box.Text.Trim()))throw new Exception("Сначала вставьте SHA-256 из доверенного источника.");
            var d=new Microsoft.Win32.OpenFileDialog{Filter="Установщик (*.exe)|*.exe"};
            if(d.ShowDialog(w)==true)launch(d.FileName,box.Text.Trim());
        }catch(Exception err){label.Text=err.Message;}
    };
    bool running=false;
    w.Closing+=(s,e)=>e.Cancel=running;
    check.Click+=async(s,e)=>{
        running=true;c.IsEnabled=false;
        try{
            if(hash!=null){
                label.Text="Скачиваю и сверяю SHA-256…";
                string dir=Directory.CreateDirectory(Path.Combine(Path.GetTempPath(),"happy-"+Guid.NewGuid().ToString("N"))).FullName;
                await Task.Run(()=>ToolOutput(Gh,"release download "+tag+" --repo github.com/"+Repo+" --pattern "+SetupName+" --dir \""+dir+"\""));
                running=false;label.Text="Файл проверяется…";launch(Path.Combine(dir,SetupName),hash);label.Text="Установщик скачан.";
            }else{
                label.Text="Проверяю GitHub…";
                var r=await Task.Run(()=>CheckSelf());
                tag=r.tag_name;
                if(TagVersion(tag)<=Self){label.Text="Новых версий нет. Последняя на GitHub — "+tag+".";return;}
                var asset=r.assets==null?null:r.assets.FirstOrDefault(x=>x.name==SetupName);
                string digest=asset==null?null:asset.digest;
                if(digest!=null&&digest.StartsWith("sha256:")&&ValidDigest(digest.Substring(7))){
                    hash=digest.Substring(7);check.Content="Скачать "+tag;label.Text="Доступна "+tag+". Перед запуском проверим SHA-256.";
                }else label.Text="Найдена "+tag+". Скачайте установщик на GitHub и вставьте SHA-256 из описания релиза.";
            }
        }catch(Exception err){label.Text=err.Message;}
        finally{running=false;c.IsEnabled=true;}
    };
    return w;
 }
}
