using System;
using System.IO;
using System.Linq;
using System.Collections.Generic;
using System.Reflection;
using System.Windows.Forms;
using System.Drawing;
using P=System.IO.Path;

partial class Manager{
 class Part{
  public string[] users; public string rel; public string[] hashes;
  public bool Plugin{get{return rel.EndsWith(".nro",StringComparison.OrdinalIgnoreCase);}}
 }
 class Package{
  public string id; public string[] deps;
  public List<Part> files=new List<Part>();
  public IEnumerable<Part> Anchors{get{return files.Any(x=>x.Plugin)?files.Where(x=>x.Plugin):files.Take(1);}}
 }
 Dictionary<string,Package> bundles=new Dictionary<string,Package>();
 Dictionary<string,Package> owners=new Dictionary<string,Package>(StringComparer.OrdinalIgnoreCase);
 Dictionary<string,string[]> names=new Dictionary<string,string[]>(StringComparer.OrdinalIgnoreCase);
 static StreamReader Resource(string name){return new StreamReader(Assembly.GetExecutingAssembly().GetManifestResourceStream(name));}
 void LoadPackages(){
  ReadMap(Resource("names"),names);
  using(var r=Resource("packages")){
   string line;while((line=r.ReadLine())!=null){
    var a=line.Split('\t');Package g;
    if(!bundles.TryGetValue(a[0],out g))bundles.Add(a[0],g=new Package{id=a[0],deps=a[3].Split(new[]{','},StringSplitOptions.RemoveEmptyEntries)});
    var f=new Part{rel=a[1].Replace('/','\\'),hashes=a[2].Split(',')};
    f.users=new[]{g.id}.Concat(a[4].Split(new[]{','},StringSplitOptions.RemoveEmptyEntries)).ToArray();
    g.files.Add(f);if(f.Plugin)owners.Add(P.GetFileName(f.rel),g);
   }
  }
  foreach(var f in bundles.Values.SelectMany(x=>x.files).Where(x=>x.users.Length>1).ToArray())
   foreach(var id in f.users.Skip(1))bundles[id].files.Add(f);
 }
 string NameFor(string key){string[] n;return names.TryGetValue(key,out n)?n[0]:key;}
 string LabelFor(Package g){return String.Join("、",g.Anchors.Select(x=>NameFor(x.Plugin?P.GetFileNameWithoutExtension(x.rel):g.id)));}
 string LocationOf(Part f,bool off){
  return off?P.Combine(Park(roots[1],1),f.Plugin?P.GetFileName(f.rel):f.rel):P.Combine(roots[1],f.rel);
 }
 void Describe(Entry e){
  Package g=null;
  if(e.hash!=null)owners.TryGetValue(e.file,out g);
  else bundles.TryGetValue(e.group,out g);
  if(e.kind==sd&&g!=null){e.group=g.id;e.bundle=g;}
  string key=e.hash==null?e.group:P.GetFileNameWithoutExtension(e.file);
  string[] n;
  e.cn=names.TryGetValue(key,out n)?n[0]:"未登记 · "+key;
  e.info=n==null?"尚无功能说明，请核对发行包。":n[1];
  if(e.hash!=null&&notes.TryGetValue(e.hash,out n)&&n.Length>=5){
   if(n[3]!="")e.cn=n[3];if(n[4]!="")e.info=n[4];
  }
  if(e.bundle!=null&&e.hash!=null&&!g.files.Any(x=>x.Plugin&&Eq(P.GetFileName(x.rel),e.file)&&x.hashes.Contains(e.hash)))e.issue="版本待核";
  if(e.kind==sd&&g==null)e.issue="未登记";
  if(e.kind==sd&&g!=null&&e.issue==""&&e.off&&g.files.Any(f=>f.users.Length==1&&File.Exists(LocationOf(f,false))))e.issue="部分停用";
 }
 void ResourceRows(){
  foreach(var g in bundles.Values){
   if(g.files.Any(f=>f.Plugin))continue;
   foreach(bool off in new[]{false,true}){
    var file=g.files.Select(f=>LocationOf(f,off)).FirstOrDefault(File.Exists);
    if(file!=null)Add(new Entry{kind=sd,group=g.id,file="资源包 / "+P.GetFileName(file),path=file,unit=file,off=off,date=File.GetLastWriteTime(file),size=-1});
   }
  }
 }
 IEnumerable<Package> Requirements(Package g){
  var seen=new HashSet<string>(CI){g.id};var queue=new Queue<string>(g.deps);
  while(queue.Count>0){var k=queue.Dequeue();if(!seen.Add(k))continue;var d=bundles[k];yield return d;foreach(var s in d.deps)queue.Enqueue(s);}
 }
 bool Live(Package g){
  return g.Anchors.Any(f=>File.Exists(LocationOf(f,false)))||g.files.Any(f=>!f.Plugin&&f.users.Length==1&&File.Exists(LocationOf(f,false)));
 }
 string[] Blockers(Package g){
  var list=bundles.Values.Where(x=>x!=g&&Requirements(x).Contains(g)&&Live(x)).Select(LabelFor).ToList();
  if(g.files.Any(f=>f.users.Length>1)||bundles.Values.Any(x=>Requirements(x).Contains(g))){
   foreach(var p in Directory.EnumerateFiles(Plugins(roots[1])).Where(p=>Eq(P.GetExtension(p),".nro"))){
    Package owner;
    if(!owners.TryGetValue(P.GetFileName(p),out owner)||!owner.files.Any(f=>f.Plugin&&Eq(P.GetFileName(f.rel),P.GetFileName(p))&&f.hashes.Contains(Hash(p))))list.Add("依赖待核 "+P.GetFileName(p));
   }
  }
  return list.ToArray();
 }
 void CheckPath(string p){
  while(!Eq(p,roots[1])){
   if(String.IsNullOrEmpty(p))throw new IOException("目录不属于指定游戏。");
   if((File.Exists(p)||Directory.Exists(p))&&Link(p))throw new IOException("拒绝移动链接 "+p);
   p=P.GetDirectoryName(p);
  }
 }
 void CheckContent(Part f,string src){
  CheckPath(src);
  if(!File.Exists(src))throw new IOException("缺少文件，未移动 "+src);
  if(!f.hashes.Contains(Hash(src)))throw new IOException("文件与已登记交付版本不符，请核对修改来源。\n"+src);
 }
 class MoveStep{public string from,to;}
 List<MoveStep> Plan(Package g,bool enable){
  var steps=new List<MoveStep>();
  if(!enable){
   var users=Blockers(g);if(users.Length>0)throw new IOException("以下项目仍在使用或可能依赖此包，请先核对并停用相关项目。\n"+String.Join("\n",users));
  }else{
   foreach(var d in Requirements(g)){
    foreach(var f in d.files){
     string src=LocationOf(f,false);
     if(!File.Exists(src)||File.Exists(LocationOf(f,true)))throw new IOException("请先完整启用前置 "+LabelFor(d)+"\n"+f.rel);
     CheckContent(f,src);
    }
   }
  }
  foreach(var f in g.files.OrderBy(x=>x.Plugin==enable?1:0)){
   string from=LocationOf(f,enable),to=LocationOf(f,!enable);
   CheckPath(to);CheckPath(from);
   if(!enable&&f.users.Any(id=>id!=g.id&&Live(bundles[id]))){
    if(File.Exists(to))throw new IOException("共用文件在停用区有冲突，请核对 "+f.rel);
    CheckContent(f,from);continue;
   }
   if(File.Exists(to)&&File.Exists(from)||Directory.Exists(to))throw new IOException("两端有冲突，保留原文件。\n"+f.rel);
   if(File.Exists(to)){CheckContent(f,to);continue;}
   CheckContent(f,from);
   steps.Add(new MoveStep{from=from,to=to});
  }
  return steps;
 }
 void PackageAction(bool preview,bool finish=false){
  var e=selected;if(e==null||mode!=1)return;
  if(!preview)CheckBusy();ValidateRoot();var g=e.bundle;
  if(g==null)throw new IOException("未登记文件归属，暂不允许整包移动。");
  bool enable=e.off&&!finish;
  if(enable&&!preview)CheckActivation();
  string deps=String.Join("、",Requirements(g).Select(LabelFor));
  string summary=LabelFor(g)+"\n整包 "+g.files.Count+" 个文件，含 "+g.files.Count(x=>x.Plugin)+" 个插件。前置 "+(deps==""?"无登记项":deps);
  if(!enable){
   int kept=g.files.Count(f=>f.users.Any(id=>id!=g.id&&Live(bundles[id])));
   if(kept>0)summary+="\n保留其他 Mod 使用中的 "+kept+" 个共用文件。";
  }
  if(preview){
   using(var dlg=new Form{Text="Switch 整包明细",Width=920,Height=610,StartPosition=FormStartPosition.CenterParent,Font=Font}){
    var body=new TextBox{ReadOnly=true,Multiline=true,WordWrap=false,ScrollBars=ScrollBars.Both,Dock=DockStyle.Fill,BackColor=Color.White};
    string[] users=Blockers(g);
    body.Text=summary.Replace("\n","\r\n")+"\r\n停用阻止项 "+(users.Length==0?"无":String.Join("、",users))+"\r\n\r\n"+String.Join("\r\n",g.files.Select(f=>{
     bool a=File.Exists(LocationOf(f,false)),b=File.Exists(LocationOf(f,true));
     return (a&&b?"冲突":a?"启用":b?"停用":"缺失")+"   "+f.rel+(f.users.Length>1?"   共用 / "+String.Join("、",f.users.Select(id=>LabelFor(bundles[id]))):"");}));
    dlg.Controls.Add(body);dlg.ShowDialog(this);
   }return;
  }
  if(!Confirm((enable?"启用":"停用")+"整个交付单元\n"+summary+"\n\n已在目标位置的同版文件会保留。请先卸下关联装备、备份存档，操作期间勿拔卡。"))return;
  var moved=new Stack<MoveStep>();UseWaitCursor=true;
  try{
   var plan=Plan(g,enable);
   foreach(var x in plan){
    Directory.CreateDirectory(P.GetDirectoryName(x.to));File.Move(x.from,x.to);moved.Push(x);
   }
  }catch(Exception ex){
   var failed=new List<string>();
   foreach(var x in moved){try{File.Move(x.to,x.from);}catch(Exception){failed.Add(x.to);}}
   throw new IOException(ex.Message+(failed.Count==0?"\n未改动或已回退。":"\n回退未完成，请勿启动游戏，先恢复以下文件。\n"+String.Join("\n",failed)));
  }finally{UseWaitCursor=false;RefreshAll();}
 }
}
