using System;
using System.IO;
using System.Linq;
using System.Collections.Generic;
using System.Text.RegularExpressions;
using System.Windows.Forms;
using P=System.IO.Path;

partial class Manager {
 class Revision{
  public string id,source,tag;
  public string[] deps;
  public Dictionary<string,string> hashes=new Dictionary<string,string>(CI);
  public IEnumerable<string> Lines(){
   yield return String.Join("\t",id,source,tag,String.Join(",",deps));
   foreach(var kv in hashes)yield return kv.Key+"\t"+kv.Value;
  }
  public static Revision Load(string path){
   var lines=File.ReadAllLines(path);var a=lines[0].Split('\t');
   var r=new Revision{id=Leaf(a[0]),source=a[1],tag=a[2],deps=a[3].Split(new[]{','},StringSplitOptions.RemoveEmptyEntries)};
   foreach(string s in lines.Skip(1)){var k=s.Split('\t');r.hashes.Add(Payload(k[0]),k[1]);}
   return r;
  }
 }
 Dictionary<string,Revision>[] ledger={new Dictionary<string,Revision>(CI),new Dictionary<string,Revision>(CI)};
 string Vault(int i){return P.Combine(i==0?P.GetDirectoryName(roots[i]):roots[i],"GU-ModManager-history");}
 static string[] Records(string dir){
  if(!Directory.Exists(dir))return new string[0];
  Need(!Link(dir),"历史目录不能是链接");
  return Directory.GetDirectories(dir).Where(x=>Regex.IsMatch(P.GetFileName(x),@"^\d{19}-[a-f0-9]{8}$")&&!File.Exists(P.Combine(x,"undone"))).OrderByDescending(x=>x,StringComparer.Ordinal).ToArray();
 }
 void LoadLedger(int i){
  var db=ledger[i];db.Clear();
  if(i==1){owners.Clear();bundles.Clear();names.Clear();LoadPackages();}
  if(!Directory.Exists(roots[i]))return;
  foreach(var dir in Records(Vault(i))){
   Need(!Link(dir),"历史记录不能是链接");
   if(!File.Exists(P.Combine(dir,"done")))continue;
   foreach(string p in Directory.GetFiles(dir,"*.state")){
    Revision r=Revision.Load(p);if(!db.ContainsKey(r.id))db.Add(r.id,r);
   }
  }
  if(i!=1)return;
  foreach(var r in db.Values.Where(x=>x.hashes.Count!=0).OrderByDescending(x=>bundles.ContainsKey(x.id)).ToArray()){
   Package g;
   if(!bundles.TryGetValue(r.id,out g))bundles.Add(r.id,g=new Package{id=r.id,deps=r.deps});
   else g.deps=g.deps.Concat(r.deps).Distinct(CI).ToArray();
   foreach(var kv in r.hashes){
    Part f=g.files.FirstOrDefault(x=>Eq(x.rel,kv.Key));
    if(f==null){
     f=bundles.Values.SelectMany(y=>y.files).FirstOrDefault(y=>Eq(y.rel,kv.Key));
     if(f==null){
      f=new Part{rel=kv.Key,users=new[]{g.id}};
      if(f.Plugin)owners.Add(P.GetFileName(f.rel),g);
     }else{
      Need(!f.Plugin&&f.hashes.Contains(kv.Value),"共享登记冲突 "+kv.Key);
      f.users=f.users.Concat(new[]{g.id}).Distinct(CI).ToArray();
     }
     g.files.Add(f);
    }
    if(f.users.Length==1)f.hashes=new[]{kv.Value};
   }
  }
 }
 class Change{
  public string id,rel,before,after,input;
  public string Line(){return String.Join("\t",id,rel,before,after);}
  public static Change Parse(string s){var a=s.Split('\t');return new Change{id=Leaf(a[0]),rel=Payload(a[1]),before=a[2],after=a[3]};}
 }
 string Target(string id,string rel){
  string root=roots[mode],path=mode==0?P.Combine(root,Leaf(id),Payload(rel)):P.Combine(root,Payload(rel));
  for(string p=path;!Eq(p,root);p=P.GetDirectoryName(p)){
   Need(!String.IsNullOrEmpty(p),"无效的目标路径");
   if(Directory.Exists(p)||File.Exists(p))Need(!Link(p),"不能穿过目录链接 "+p);
  }
  return path;
 }
 static string Actual(string path){return File.Exists(path)?Hash(path):"";}
 static string Backup(string dir,int i){return P.Combine(dir,i+".old");}
 static string Ready(string dir,int i){return P.Combine(dir,i+".new");}
 static void Log(string path,IEnumerable<string> lines){
  using(var f=new FileStream(path,FileMode.CreateNew,FileAccess.Write)){
   using(var w=new StreamWriter(f,System.Text.Encoding.UTF8,4096,true))foreach(var s in lines)w.WriteLine(s);
   f.Flush(true);
  }
 }
 void ClearEmpty(List<Change> plan){
  if(mode!=0)return;
  foreach(var x in plan){
   string leaf=P.Combine(roots[0],x.id);
   for(string p=P.GetDirectoryName(Target(x.id,x.rel));!Eq(p,roots[0]);p=P.GetDirectoryName(p)){
    if(!Directory.Exists(p)||Directory.EnumerateFileSystemEntries(p).Any())break;
    Directory.Delete(p);if(Eq(p,leaf))break;
   }
  }
 }
 void Restore(string dir,bool partial){
  Need(!Link(dir),"历史目录不可用");
  var plan=File.ReadAllLines(P.Combine(dir,"changes.tsv")).Select(Change.Parse).ToList();
  for(int i=0;i<plan.Count;i++){
   var x=plan[i];string dest=Target(x.id,x.rel),old=Backup(dir,i),now=Actual(dest);
   if(partial&&now==x.before)continue;
   Need(now==x.after||(partial&&now==""),"回退目标已改变，请先恢复原启停状态并核对 "+dest);
   if(x.before!="")Need(File.Exists(old)&&!Link(old)&&Hash(old)==x.before,"备份缺失或损坏 "+old);
  }
  if(!File.Exists(P.Combine(dir,"restoring")))Log(P.Combine(dir,"restoring"),new[]{"1"});
  for(int i=plan.Count-1;i>=0;i--){
   var x=plan[i];string dest=Target(x.id,x.rel),old=Backup(dir,i);
   string now=Actual(dest);if(now==x.before)continue;
   Need(now==x.after||now=="","文件已变化 "+dest);
   if(now!="")File.Move(dest,P.Combine(dir,i+".removed"));
   if(x.before!=""){Directory.CreateDirectory(P.GetDirectoryName(dest));File.Move(old,dest);}
   Need(Actual(dest)==x.before,"恢复校验未通过 "+dest);
  }
  ClearEmpty(plan);Log(P.Combine(dir,"undone"),new[]{"1"});
 }
 static bool Pending(string dir){return File.Exists(P.Combine(dir,"changes.tsv"))&&(!File.Exists(P.Combine(dir,"done"))||File.Exists(P.Combine(dir,"restoring")));}
 void CheckBusy(){
  ValidateRoot();
  Need(errors[mode]=="","扫描不完整 "+errors[mode]);
  Need(mode!=0||System.Diagnostics.Process.GetProcessesByName("mhgurecomp").Length==0,"请先退出重编版。");
  Need(!Records(Vault(mode)).Any(Pending),"存在未完成的文件操作，请先点回退。");
 }
 void Commit(string titleText,List<Change> plan,List<Revision> state,Space ids){
  CheckBusy();Need(plan.Count>0,"文件内容相同，无需安装。");
  Need(plan.Select(x=>Target(x.id,x.rel)).Distinct(CI).Count()==plan.Count,"多个包写入相同路径，未安装。");
  string dir=P.Combine(Vault(mode),DateTime.UtcNow.Ticks.ToString("D19")+"-"+Guid.NewGuid().ToString("N").Substring(0,8));
  Directory.CreateDirectory(dir);
  for(int i=0;i<state.Count;i++)Log(P.Combine(dir,i+".state"),state[i].Lines());
  Log(P.Combine(dir,"ids.tsv"),ids.additions);
  Log(P.Combine(dir,"label.txt"),new[]{titleText});
  for(int i=0;i<plan.Count;i++){
   var x=plan[i];var target=Target(x.id,x.rel);
   Need(Actual(target)==x.before&&!Directory.Exists(target),"目标文件变化 "+target);
   if(x.after=="")continue;
   File.Copy(x.input,Ready(dir,i));Need(Hash(Ready(dir,i))==x.after,"暂存文件校验失败 "+x.rel);
  }
  Log(P.Combine(dir,"plan.tmp"),plan.Select(x=>x.Line()));File.Move(P.Combine(dir,"plan.tmp"),P.Combine(dir,"changes.tsv"));
  try{
   for(int i=0;i<plan.Count;i++){
    var x=plan[i];string dest=Target(x.id,x.rel);
    Need(Actual(dest)==x.before,"写入前文件已变化 "+dest);
    if(x.before!="")File.Move(dest,Backup(dir,i));
    if(x.after!=""){Directory.CreateDirectory(P.GetDirectoryName(dest));File.Move(Ready(dir,i),dest);}
    Need(Actual(dest)==x.after,"装机回读不一致 "+dest);
   }
   ClearEmpty(plan);Log(P.Combine(dir,"done"),new[]{"1"});
  }catch(Exception err){
   try{Restore(dir,true);}catch(Exception rollback){throw new IOException(err.Message+"\n恢复未完成，请勿启动游戏。点击回退重试。\n"+rollback.Message);}
   throw new IOException(err.Message+"\n已恢复操作前的文件。");
  }
 }
 void Undo(){
  ValidateRoot();
  var dir=Records(Vault(mode)).FirstOrDefault(d=>File.Exists(P.Combine(d,"changes.tsv")));
  Need(dir!=null,"该端还没有可回退的安装、更新或卸载记录。");
  bool partial=Pending(dir);
  var changes=File.ReadAllLines(P.Combine(dir,"changes.tsv")).Select(Change.Parse).ToList();
  if(!partial){
   CheckRestoreNumbers(dir,changes);
   foreach(var id in changes.Select(x=>x.id).Distinct(CI)){
    Need(!IsParked(id),"请先启用 "+id+" 再回退。");
    GuardRemoval(id,changes.Select(x=>x.id).ToArray());
    if(changes.Any(x=>x.id==id&&x.before!=""&&x.after=="")){
     foreach(var dep in Dependencies(id))CheckDependency(dep);
    }
    if(mode==1&&bundles.ContainsKey(id))foreach(var f in bundles[id].files.Where(x=>x.users.Length>1)){
     if(changes.Any(c=>Eq(c.rel,f.rel)&&c.before==""))
      Need(!f.users.Any(x=>!Eq(x,id)&&Active(x)&&!changes.Any(c=>Eq(c.id,x))),"共享资源仍在使用 "+f.rel);
    }
   }
  }
  if(!Confirm((partial?"恢复中断的操作":"回退最近一次操作")+"\n"+File.ReadAllText(P.Combine(dir,"label.txt"))+"\n涉及 "+changes.Count+" 个文件。"))return;
  try{UseWaitCursor=true;Restore(dir,partial);}finally{RefreshAll();}
 }
}
