using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using P=System.IO.Path;
using Row=System.Collections.Generic.Dictionary<string,object>;

partial class Manager {
 const string TableRoot=@"romfs\nativeNX\table\";
 static readonly JavaScriptSerializer Json=new JavaScriptSerializer{MaxJsonLength=16777216};
 class Definition {
  public string scope,owner,rel;
  public long number;
  public Row row;
  public string Key {get{return scope+":"+number;}}
  public string FileKey {get{return owner+"\t"+rel;}}
  public string Identity {get{return FileKey+"\t"+Key;}}
 }
 class Table {
  public SourceFile source;
  public string scope;
  public object body;
  public List<Definition> defs=new List<Definition>();
 }
 static int Number(Row row,string key){
  object value;
  Need(row.TryGetValue(key,out value)&&value is int&&(int)value>=0,"缺少有效数字 "+key);
  return (int)value;
 }
 static Table ParseIds(string owner,string rel,string path){
  if(!rel.StartsWith(TableRoot,StringComparison.OrdinalIgnoreCase)||!Eq(P.GetExtension(rel),".json"))return null;
  string kind=rel.Substring(TableRoot.Length).ToLowerInvariant();
  string scope,rowsKey,field="id";
  if(kind.StartsWith(@"equipment\weapon\")){scope="weapon";rowsKey="equipments";}
  else if(kind.StartsWith(@"equipment\armor\")){scope="armor";rowsKey="equipments";}
  else if(kind.StartsWith(@"item\")){scope="item";rowsKey="items";}
  else if(kind.StartsWith(@"quest\")){scope="quest";rowsKey="quests";field="quest_id";}
  else if(kind.StartsWith(@"monster_reward\")){scope="reward";rowsKey="rewards";field="species";}
  else return null;
  var t=new Table{body=Json.DeserializeObject(File.ReadAllText(path))};
  var root=t.body as Row;
  if(scope=="weapon"){
   var m=Regex.Match(kind,@"\\w(\d+)\\");
   int w=root!=null&&root.ContainsKey("weapon")?Number(root,"weapon"):m.Success?int.Parse(m.Groups[1].Value):-1;
   Need(w>=0&&w<=255&&(!m.Success||int.Parse(m.Groups[1].Value)==w),"武器类型与目录不符 "+rel);
   scope=w>=16?"extended":"w"+w.ToString("D2");
  }
  t.scope=scope;
  if(scope=="armor"&&root!=null&&!root.ContainsKey("equipments")&&root.ContainsKey("armor"))rowsKey="armor";
  object rows=root!=null&&root.ContainsKey(rowsKey)?root[rowsKey]:t.body;
  foreach(object value in rows as object[]??new[]{rows}){
   var row=value as Row;Need(row!=null,"登记表格式未知 "+rel);
   var d=new Definition{owner=owner,rel=rel,scope=scope,number=scope=="quest"?(long)QuestNumber(row[field]):Number(row,field),row=row};
   if(scope=="armor")d.scope+="/"+Number(row.ContainsKey("part")?row:root??row,"part");
   if(scope=="reward")d.scope+="/"+Number(row,"rank");
   t.defs.Add(d);
  }
  return t;
 }
 class Space {
  public Dictionary<string,string> assigned=new Dictionary<string,string>(CI);
  public Dictionary<string,string> used=new Dictionary<string,string>(CI);
  public List<string> issues=new List<string>();
  public List<string> additions=new List<string>();
  public List<string> changes=new List<string>();
  public int live;
  public void Reserve(string original,string actual,bool save){
   string previous;
   if(assigned.TryGetValue(original,out previous)){
    Need(Eq(previous,actual),"历史编号映射不一致 "+original);return;
   }
   if(used.TryGetValue(actual,out previous)){
    issues.Add(actual+"   "+previous.Replace('\t',' ')+"  ↔  "+original.Replace('\t',' '));return;
   }
   used.Add(actual,original);assigned.Add(original,actual);
   if(save)additions.Add(original+"\t"+actual);
  }
 }
 static string ResourceNumber(string rel){
  var m=Regex.Match(rel,@"^romfs\\nativeNX\\arc\\enemy\\em(\d{3})_(\d{2})\.arc$",RegexOptions.IgnoreCase);
  if(m.Success)return "物种资源:"+m.Groups[1].Value+"_"+m.Groups[2].Value;
  m=Regex.Match(rel,@"^romfs\\nativeNX\\arc\\stage\\m(\d+)d\.arc$",RegexOptions.IgnoreCase);
  if(m.Success)return "场地资源:"+int.Parse(m.Groups[1].Value);
  m=Regex.Match(rel,@"^romfs\\nativeNX\\loc\\arc\\quest\\q(\d+)\.arc$",RegexOptions.IgnoreCase);
  if(m.Success)return "任务资源:"+uint.Parse(m.Groups[1].Value);
  return null;
 }
 IEnumerable<string> ContentRoots(){
  foreach(string dir in new[]{roots[mode],Park(roots[mode],mode)}){
   if(!Directory.Exists(dir))continue;
   foreach(string root in mode==0?Directory.GetDirectories(dir):new[]{dir}){
    Need(!Link(root),"无法检查目录链接 "+root);
    yield return root;
   }
  }
 }
 Dictionary<string,List<string>> ResourceIndex(){
  var index=new Dictionary<string,List<string>>(CI);
  foreach(string root in ContentRoots()){
   foreach(string suffix in new[]{@"arc\enemy",@"arc\stage",@"loc\arc\quest"}){
    string dir=P.Combine(root,@"romfs\nativeNX",suffix);
    if(!Directory.Exists(dir))continue;
    foreach(string path in Directory.GetFiles(dir,"*.arc")){
     string number=ResourceNumber(path.Substring(root.Length+1));
     if(number==null)continue;
     if(!index.ContainsKey(number))index[number]=new List<string>();
     index[number].Add(path);
    }
   }
  }
  return index;
 }
 void CheckResourceIds(Dictionary<string,List<SourceFile>> groups){
  var numbers=ResourceIndex();
  foreach(var pair in groups)foreach(var f in pair.Value){
   string key=ResourceNumber(f.rel);
   if(key==null)continue;
   List<string> occupied;
   if(!numbers.TryGetValue(key,out occupied))numbers[key]=occupied=new List<string>();
   foreach(var path in occupied){
    if(Eq(path,Target(pair.Key,f.rel)))continue;
    Need(Hash(path)==f.hash,key+" 冲突，涉及二进制资源，保留现有文件。\n"+path);
   }
   occupied.Add(f.temp);
  }
 }
 void CheckRestoreNumbers(string dir,List<Change> changes){
  var s=ScanIds();
  for(int i=0;i<changes.Count;i++){
   var x=changes[i];
   if(x.before=="")continue;
   var t=ParseIds(x.id,x.rel,Backup(dir,i));
   if(t==null)continue;
   foreach(var d in t.defs){
    string other;
    if(s.used.TryGetValue(d.Key,out other))
     Need(other.StartsWith(d.FileKey+"\t",StringComparison.OrdinalIgnoreCase),"回退会占用已有编号 "+d.Key+" / "+other);
   }
  }
 }


 string OwnerOf(string rel){
  var g=bundles.Values.FirstOrDefault(x=>x.files.Any(f=>Eq(f.rel,rel)));
  return g==null?"外部文件":g.id;
 }
 IEnumerable<KeyValuePair<string,string>> Mounted(){
  foreach(string root in ContentRoots()){
   string folder=P.Combine(root,TableRoot);
   if(!Directory.Exists(folder))continue;
   foreach(string p in Walk(folder).Where(p=>Eq(P.GetExtension(p),".json"))){
    string rel=p.Substring(root.Length+1);
    yield return new KeyValuePair<string,string>(mode==0?P.GetFileName(root):OwnerOf(rel),p);
   }
  }
 }
 Space ScanIds(){
  var s=new Space();
  string vault=Vault(mode);
  if(Directory.Exists(vault)){
   Need(!Link(vault),"历史目录链接");
   foreach(string dir in Directory.GetDirectories(vault)){
    string record=P.Combine(dir,"ids.tsv");
    if(!File.Exists(record)||!File.Exists(P.Combine(dir,"done")))continue;
    Need(!Link(dir)&&!Link(record),"映射文件链接");
    foreach(string line in File.ReadLines(record)){
     int tab=line.LastIndexOf('\t');Need(tab>0,"编号记录损坏 "+dir);
     s.Reserve(line.Substring(0,tab),line.Substring(tab+1),false);
    }
   }
  }
  var present=new HashSet<string>(CI);
  foreach(var entry in Mounted()){
   string p=entry.Value;
   string rel=p.Substring(p.LastIndexOf(TableRoot,StringComparison.OrdinalIgnoreCase));
   Table table=ParseIds(entry.Key,rel,p);
   if(table==null)continue;
   foreach(var d in table.defs){
    s.live++;
    if(!present.Add(d.Key))s.issues.Add("重复启用或停用副本 "+d.Key+" "+p);
    string owner;
    if(s.used.TryGetValue(d.Key,out owner)&&owner.StartsWith(d.FileKey+"\t",StringComparison.OrdinalIgnoreCase))continue;
    if(s.assigned.ContainsKey(d.Identity)&&!Eq(s.assigned[d.Identity],d.Key)){
     s.issues.Add("实际编号偏离历史 "+d.Key+" "+p);continue;
    }
    s.Reserve(d.Identity,d.Key,true);
   }
  }
  return s;
 }
 static void ReplaceValue(Row row,string field,string scope,Dictionary<string,int> map){
  object v;int target;
  if(row.TryGetValue(field,out v)&&v is int&&map.TryGetValue(scope+":"+v,out target))row[field]=target;
 }
 static void References(object obj,string scope,Dictionary<string,int> map,string context=""){
  var children=obj as object[];
  if(children!=null){
   foreach(var child in children)References(child,scope,map,context);
   return;
  }
  var row=obj as Row;if(row==null)return;
  if(scope=="reward"&&context=="entries")ReplaceValue(row,"item","item",map);
  if(context=="derived_from"||context=="derivations"||context=="derives"){
   ReplaceValue(row,"from",scope,map);
   ReplaceValue(row,"target",scope,map);
  }
  foreach(var pair in row){
   var list=pair.Value as object[];
   if(list!=null&&(pair.Key=="items"||pair.Key=="derive_id"||pair.Key=="materials")){
    for(int i=0;i<list.Length;i++){
     object[] a=list;int j=i;
     if(pair.Key=="materials"){a=list[i] as object[];j=0;Need(a!=null&&a.Length==2,"未知配方格式");}
     int n;
     if(a[j] is int&&map.TryGetValue((pair.Key=="derive_id"?scope:"item")+":"+a[j],out n))a[j]=n;
    }
   }
   References(pair.Value,scope,map,pair.Key);
  }
 }
 static int Allocate(Definition d,Space s,HashSet<string> requested){
  bool item=d.scope=="item"&&d.number>=2991&&d.number<=65534;
  bool weapon=Regex.IsMatch(d.scope,@"^w(0[0-46-9]|1[0-4])$")&&d.number>=200&&d.number<=255;
  Need(item||weapon,"该类冲突需要完整的二进制或存档引用支持，已阻止安装 "+d.Key+" / "+d.rel);
  for(int n=item?65534:255;n>=(item?2991:200);n--){
   string k=d.scope+":"+n;
   if(!s.used.ContainsKey(k)&&!requested.Contains(k))return n;
  }
  throw new IOException("可用编号已耗尽 "+d.scope);
 }
 static bool ClosedFile(SourceFile f){
  string p=f.rel.ToLowerInvariant();
  return p.StartsWith(TableRoot.ToLowerInvariant())&&p.EndsWith(".json") ||
   p.StartsWith(@"romfs\nativenx\arc\weapon\")&&p.EndsWith(".arc") ||
   p.StartsWith(@"romfs\nativenx\arc\gu_ports\")&&p.EndsWith(".arc");
 }
 Space PrepareIds(Dictionary<string,List<SourceFile>> groups){
  CheckResourceIds(groups);
  Space s=ScanIds();
  var tables=new Dictionary<string,List<Table>>(CI);
  var requested=new HashSet<string>(CI);
  foreach(var pair in groups){
   var rows=new List<Table>();tables.Add(pair.Key,rows);
   foreach(var file in pair.Value){
    Table t=ParseIds(pair.Key,file.rel,file.temp);
    if(t==null)continue;
    t.source=file;rows.Add(t);
    foreach(var d in t.defs)requested.Add(d.Key);
   }
  }
  foreach(var group in groups){
   string prefix=group.Key+"\t";
   var historical=s.assigned.Where(x=>x.Key.StartsWith(prefix,StringComparison.OrdinalIgnoreCase)
    &&!x.Key.EndsWith("\t"+x.Value,StringComparison.OrdinalIgnoreCase));
   foreach(var old in historical){
    Need(tables[group.Key].SelectMany(t=>t.defs).Any(d=>Eq(d.Identity,old.Key)),
      "此包曾经重映射。为保持存档和引用一致，请提供包含原始登记表的完整更新。\n"+old.Key);
   }
  }
  if(requested.Count==0)return s;
  Need(s.issues.Count==0,"已有编号冲突，请先查看 ID 检查。\n"+String.Join("\n",s.issues.Take(5)));
  foreach(var pair in tables){
   var map=new Dictionary<string,int>(CI);
   var seen=new HashSet<string>(CI);
   foreach(var d in pair.Value.SelectMany(x=>x.defs)){
    Need(seen.Add(d.Key),"同一包重复定义，引用无法区分 "+d.Key);
    string actual;
    if(!s.assigned.TryGetValue(d.Identity,out actual)){
     actual=d.Key;
     if(s.used.ContainsKey(actual))actual=d.scope+":"+Allocate(d,s,requested);
     s.Reserve(d.Identity,actual,true);
    }
    if(!Eq(actual,d.Key)){
     int id=int.Parse(actual.Split(':').Last());
     map.Add(d.Key,id);d.row["id"]=id;
     s.changes.Add(pair.Key+"   "+d.Key+" → "+actual);
    }
   }
   if(map.Count==0)continue;
   var batch=groups[pair.Key];
   Need(groups.Count==1&&batch.All(ClosedFile)&&batch.Count(x=>x.rel.EndsWith(".json",StringComparison.OrdinalIgnoreCase))==pair.Value.Count&&pair.Value.All(t=>t.scope!="quest"),
    "发现编号冲突，包内含 NRO、任务或未识别引用，无法安全改写。\n"+String.Join("\n",s.changes));
   Need(!Current().Any(e=>Eq(e.group,pair.Key)&&e.hash!=null),"已装插件可能固化编号，禁止改写。");
   foreach(var known in Mounted().Where(x=>Eq(x.Key,pair.Key))){
    var relative=known.Value.Substring(known.Value.LastIndexOf(TableRoot,StringComparison.OrdinalIgnoreCase));
    Need(batch.Any(f=>Eq(f.rel,relative)),"涉及已映射编号的更新请提供完整数据包，缺少 "+relative);
   }
   foreach(var t in pair.Value){
    string previous=Json.Serialize(t.body);
    References(t.body,t.scope,map);
    if(previous==Json.Serialize(t.body)&&!t.defs.Any(d=>map.ContainsKey(d.Key)))continue;
    File.WriteAllText(t.source.temp,Json.Serialize(t.body),new UTF8Encoding(false));
    t.source.hash=Hash(t.source.temp);
    var check=ParseIds(pair.Key,t.source.rel,t.source.temp);
    Need(check.defs.Select(x=>x.Key).SequenceEqual(t.defs.Select(x=>s.assigned[x.Identity])),"编号写入回读失败");
   }
  }
  return s;
 }
 void CheckActivation(){
  var current=ScanIds();
  Need(current.issues.Count==0,"启用前需处理编号冲突。\n"+String.Join("\n",current.issues.Take(5)));
 }
 void AuditIds(){
  Need(mode<2,"请选择重编版或 Switch 安装目录。");
  ValidateRoot();var s=ScanIds();
  using(var dialog=new Form{Text="ID 检查 · "+(mode==0?pc:sd),Width=940,Height=620,StartPosition=FormStartPosition.CenterParent,Font=Font}){
   var resources=ResourceIndex();
   int collisions=resources.Values.Count(v=>v.Count>1&&v.Select(Hash).Distinct().Count()>1);
   var lines=new List<string>{"登记行 "+s.live+"    已占用或保留 "+s.used.Count+"    登记冲突 "+s.issues.Count+"    资源冲突 "+collisions,
    "范围包括启用区、停用区和 2.0 历史。插件内部注册需另核。",""};
   lines.AddRange(s.issues);
   foreach(var kv in resources.OrderBy(k=>k.Key)){
    bool conflict=kv.Value.Count>1&&kv.Value.Select(Hash).Distinct().Count()>1;
    lines.Add((conflict?"资源冲突 ":"")+kv.Key+"   "+String.Join(" / ",kv.Value));
   }
   lines.AddRange(s.assigned.OrderBy(x=>x.Value).Select(x=>x.Value+"   ←   "+x.Key.Replace('\t',' ')));
   dialog.Controls.Add(new TextBox{Dock=DockStyle.Fill,Multiline=true,ReadOnly=true,WordWrap=false,ScrollBars=ScrollBars.Both,Lines=lines.ToArray()});
   dialog.ShowDialog(this);
  }
 }
}
