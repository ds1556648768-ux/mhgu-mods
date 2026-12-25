using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.IO.Compression;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using P=System.IO.Path;
[assembly:DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
partial class Manager {
 static readonly StringComparer CI=StringComparer.OrdinalIgnoreCase;
 static void Need(bool ok,string msg){if(!ok)throw new IOException(msg);}
 static string Relative(string path){
  path=path.Replace('/','\\');
  foreach(var n in path.Split('\\'))Need(n.Length>0&&n.Trim()==n&&!n.EndsWith(".")&&n.IndexOfAny(P.GetInvalidFileNameChars())<0&&
   !Regex.IsMatch(n,@"^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\.|$)",RegexOptions.IgnoreCase),"拒绝不安全路径 "+path);
  return path;
 }
 static string Leaf(string name){Need(!Relative(name).Contains("\\"),"包名无效");return name;}
 static string Payload(string path){
  path=Relative(path);
  Need(path.StartsWith(@"romfs\nativeNX\",StringComparison.OrdinalIgnoreCase)&&!path.StartsWith(@"romfs\nativeNX\forge\",StringComparison.OrdinalIgnoreCase),"超出 Mod 内容目录 "+path);
  Need(!Regex.IsMatch(path,@"\.(exe|dll|bat|ps1|cmd|lnk|vbs|sys|com|msi|scr|url)$",RegexOptions.IgnoreCase),"不安装可执行附件 "+path);
  if(path.EndsWith(".nro",StringComparison.OrdinalIgnoreCase))Need(Eq(P.GetDirectoryName(path),nx),"NRO 目录不明确 "+path);
  return path;
 }
 static IEnumerable<string> Walk(string root){
  Need(!Link(root),"目录链接不可导入 "+root);
  foreach(string p in Directory.EnumerateFileSystemEntries(root)){
   Need(!Link(p),"文件链接不可导入 "+p);
   if(Directory.Exists(p)){foreach(var f in Walk(p))yield return f;}else yield return p;
  }
 }
 // No archive entry is extracted by its supplied pathname.
 static class Archive{
  const string lib="archiveint.dll";
  [DllImport(lib,CallingConvention=CallingConvention.Cdecl)]internal static extern IntPtr archive_read_new();
  [DllImport(lib,CallingConvention=CallingConvention.Cdecl)]internal static extern int archive_read_support_format_all(IntPtr a);
  [DllImport(lib,CallingConvention=CallingConvention.Cdecl,CharSet=CharSet.Unicode,ExactSpelling=true)]internal static extern int archive_read_open_filename_w(IntPtr a,string path,UIntPtr size);
  [DllImport(lib,CallingConvention=CallingConvention.Cdecl)]internal static extern int archive_read_next_header(IntPtr a,out IntPtr e);
  [DllImport(lib,CallingConvention=CallingConvention.Cdecl)]internal static extern IntPtr archive_entry_pathname_w(IntPtr e);
  [DllImport(lib,CallingConvention=CallingConvention.Cdecl)]internal static extern IntPtr archive_entry_hardlink_w(IntPtr e);
  [DllImport(lib,CallingConvention=CallingConvention.Cdecl)]internal static extern int archive_entry_filetype(IntPtr e);
  [DllImport(lib,CallingConvention=CallingConvention.Cdecl)]internal static extern long archive_entry_size(IntPtr e);
  [DllImport(lib,CallingConvention=CallingConvention.Cdecl)]internal static extern IntPtr archive_read_data(IntPtr a,[Out]byte[] data,UIntPtr count);
  [DllImport(lib,CallingConvention=CallingConvention.Cdecl)]internal static extern int archive_read_free(IntPtr a);
 }
 class SourceFile{
  public string prefix,rel,temp,hash;
  public bool plugin{get{return Eq(P.GetExtension(rel),".nro");}}
 }
 class Incoming:IDisposable{
  public string folder=P.Combine(P.GetTempPath(),"GU-"+Guid.NewGuid().ToString("N")),origin;
  public List<SourceFile> files=new List<SourceFile>();
  long bytes;
  public string[] requires=new string[0];public string version="";bool hasInfo;
  public Dictionary<string,AuthorCategories> categoryMetadata=new Dictionary<string,AuthorCategories>(CI);
  public Incoming(){Directory.CreateDirectory(folder);}
  public void Dispose(){foreach(string f in Directory.GetFiles(folder))File.Delete(f);Directory.Delete(folder);}
  void Part(string raw,long size,Action<Stream> write){
   while(raw.StartsWith("./")||raw.StartsWith(".\\"))raw=raw.Substring(2);
   string n=Relative(raw),prefix="",rel=null;
   if(Regex.IsMatch(n,@"(^|\\)(__MACOSX|\.git|target|baseline|reference|backups?|rollback|src)(\\|$)",RegexOptions.IgnoreCase))return;
   if(Eq(P.GetFileName(n),"quest-category.json")){
    Need(size>=0&&size<=65536,"作者类别文件过大");
    string key=P.GetDirectoryName(n)??"";Need(!categoryMetadata.ContainsKey(key),"同目录重复作者类别文件");
    using(var mem=new MemoryStream()){write(mem);Need(mem.Length==size,"作者类别文件长度不符");categoryMetadata.Add(key,AuthorCategories.Parse(System.Text.Encoding.UTF8.GetString(mem.ToArray())));}
    return;
   }
   if(Eq(P.GetFileName(n),"gu-mod.json")){
    Need(!hasInfo&&size<=65536,"多个或过大的 gu-mod.json");hasInfo=true;
    using(var mem=new MemoryStream()){
     write(mem);var json=new System.Web.Script.Serialization.JavaScriptSerializer().DeserializeObject(System.Text.Encoding.UTF8.GetString(mem.ToArray()).TrimStart('\ufeff')) as Dictionary<string,object>;
     Need(json!=null,"gu-mod.json 格式不正确");
     if(json.ContainsKey("requires"))requires=((object[])json["requires"]).Select(v=>Leaf((string)v)).ToArray();
     if(json.ContainsKey("version"))version=Leaf((string)json["version"]);
    }return;
   }
   var id=Regex.Match(n,@"(?:^|\\)atmosphere\\contents\\([^\\]+)\\",RegexOptions.IgnoreCase);
   if(id.Success)Need(Eq(id.Groups[1].Value,title),"压缩包包含其他游戏 Title ID。");
   var m=Regex.Match(n,@"(?:^|\\)(?:romfs\\)?nativeNX\\(.+)$",RegexOptions.IgnoreCase);
   if(m.Success){
    prefix=n.Substring(0,m.Index);rel=@"romfs\nativeNX\"+m.Groups[1].Value;
    if(rel.StartsWith(@"romfs\nativeNX\forge\",StringComparison.OrdinalIgnoreCase))return;
   }else if(Eq(P.GetExtension(n),".nro")){
    Need(n.Split('\\').Length<=2,"独立 NRO 来源不明确，请单独拖入 "+n);
    prefix=P.GetDirectoryName(n)??"";rel=P.Combine(nx,P.GetFileName(n));
   }else return;
   Payload(rel);Need(!Eq(rel,CategoryRel)&&!Eq(rel,GeneratedCategoryDir)&&!Eq(rel,OldGeneratedCategoryDir)&&!rel.StartsWith(GeneratedCategoryDir+"\\",StringComparison.OrdinalIgnoreCase)&&!rel.StartsWith(OldGeneratedCategoryDir+"\\",StringComparison.OrdinalIgnoreCase),"扩展任务分类由玩家管理器生成，不能随普通 MOD 覆盖。");
   Need(size>=(Eq(P.GetExtension(rel),".nro")?128:0)&&size<=2147483648L&&(bytes+=size)<=8589934592L&&files.Count<50000,"文件过大或长度不合法 "+n);
   string path=P.Combine(folder,files.Count.ToString());
   using(var t=new FileStream(path,FileMode.CreateNew,FileAccess.Write)){write(t);Need(t.Length==size,"文件长度不符 "+n);}
   var f=new SourceFile{prefix=prefix,rel=rel,temp=path,hash=Hash(path)};
   if(f.plugin)using(var r=new BinaryReader(File.OpenRead(path))){
    r.BaseStream.Position=16;Need(r.ReadUInt32()==0x304f524e,"NRO0 文件头无效 "+n);
    r.BaseStream.Position=24;var length=r.ReadUInt32();Need(length>=128&&length<=size,"NRO 长度无效 "+n);
   }
   files.Add(f);
  }
  void Native(string path){
   var a=Archive.archive_read_new();Need(a!=IntPtr.Zero,"无法读取归档。");
   try{
    Archive.archive_read_support_format_all(a);
    Need(Archive.archive_read_open_filename_w(a,path,(UIntPtr)65536)==0,"Windows 无法读取此归档。");
    IntPtr e;int rc;byte[] buf=new byte[131072];
    while((rc=Archive.archive_read_next_header(a,out e))==0){
     int type=Archive.archive_entry_filetype(e);if(type==16384)continue;
     Need(type==32768&&Archive.archive_entry_hardlink_w(e)==IntPtr.Zero,"不支持归档中的链接。");
     string name=Marshal.PtrToStringUni(Archive.archive_entry_pathname_w(e));long size=Archive.archive_entry_size(e);
     Part(name,size,t=>{while(true){long n=Archive.archive_read_data(a,buf,(UIntPtr)buf.Length).ToInt64();if(n==0)break;
      Need(n>0&&t.Length+n<=size,"归档损坏、加密或格式不支持。");t.Write(buf,0,(int)n);}});
    }
    Need(rc==1,"归档读取未完成。");
   }finally{Archive.archive_read_free(a);}
  }
  public void Read(string input){
   input=P.GetFullPath(input).TrimEnd('\\');origin=Leaf(P.GetFileName(input));
   if(Directory.Exists(input)){
    var stem=Eq(origin,"romfs")||Eq(origin,"nativeNX")?origin+"\\":"";
    foreach(string path in Walk(input)){
     var fi=new FileInfo(path);Part(stem+path.Substring(input.Length+1),fi.Length,t=>{using(var s=fi.OpenRead())s.CopyTo(t);});
    }
   }else if(Eq(P.GetExtension(input),".zip")){
    using(var z=ZipFile.OpenRead(input))foreach(var e in z.Entries){
     if(e.Name.Length==0)continue;
     Part(e.FullName,e.Length,t=>{using(var s=e.Open()){
      byte[] buf=new byte[65536];int n;while((n=s.Read(buf,0,buf.Length))>0){Need(t.Length+n<=e.Length,"ZIP 长度异常");t.Write(buf,0,n);}
     }});
    }
   }else if(Regex.IsMatch(input,@"\.(7z|rar)$",RegexOptions.IgnoreCase)){
    try{Native(input);}catch(DllNotFoundException){throw new IOException("此 Windows 缺少归档组件，请解压后拖入目录。");}
    catch(EntryPointNotFoundException){throw new IOException("归档组件版本不支持，请解压后拖入目录。");}
   }
   else if(Eq(P.GetExtension(input),".nro"))Part(origin,new FileInfo(input).Length,t=>{using(var s=File.OpenRead(input))s.CopyTo(t);});
   Need(files.Where(x=>x.plugin).Select(x=>x.hash).Distinct().Count()==files.Count(x=>x.plugin),"包中存在内容相同的重复插件。");
   Need(files.Count!=0,"未发现可安装的 romfs/nativeNX 或独立 NRO。");
  }
 }
}
