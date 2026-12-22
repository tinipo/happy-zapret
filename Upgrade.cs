using System;
using System.IO;
using System.Diagnostics;
using System.Windows.Forms;
using System.Reflection;
[assembly:AssemblyTitle("happy zapret")]
[assembly:AssemblyVersion("1.3.0.0")]
[assembly:AssemblyFileVersion("1.3.0.0")]
partial class Watch {
 static bool NeedsUpgrade(){
 if(!Installed()||Same(Application.ExecutablePath,helper))return false;
 var current=FileVersionInfo.GetVersionInfo(helper);
 return new Version(current.FileMajorPart,current.FileMinorPart,current.FileBuildPart,current.FilePrivatePart)<typeof(Watch).Assembly.GetName().Version;
 }
}
