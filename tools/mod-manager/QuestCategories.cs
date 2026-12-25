using System;
using System.Collections.Generic;
using System.Drawing;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows.Forms;
using P=System.IO.Path;
using Row=System.Collections.Generic.Dictionary<string,object>;

partial class Manager {
 const string CategoryRel=@"romfs\nativeNX\gu-quest-manager\quest-categories.json";
 const string CategoryBundle="zz-gu-quest-categories";
 const string DirectCategoryDir=@"romfs\nativeNX\table\quest-category";
 // Versioned private author-only directory; pre-2.2 files may contain guessed
 // categories and must never be reused as declarations.
 const string OldGeneratedCategoryDir=@"romfs\nativeNX\gu-quest-manager\generated";
 const string GeneratedCategoryDir=@"romfs\nativeNX\gu-quest-manager\generated-v2";
 const string FollowAuthor="跟随作者";
 static readonly string[] CatKeys={"Frontier","Explorer","4G","Online","Sunbreak","Original","Other"};
 static readonly string[] CatNames={"边境","探索","4G","Online","曙光","原创任务","其他来源"};
 static string CategoryKey(object v){
  var s=v as string;var i=Array.FindIndex(CatKeys,x=>Eq(x,s));
  Need(i>=0,"未知任务来源类别（Frontier / Explorer / 4G / Online / Sunbreak / Original / Other） "+s);
  return CatKeys[i];
 }
 static bool IsQuest(uint id){return id>=10000000u;}
 static uint QuestNumber(object v){
  uint n;Need((v is int||v is long||v is uint||v is decimal)&&uint.TryParse(Convert.ToString(v,CultureInfo.InvariantCulture),NumberStyles.None,CultureInfo.InvariantCulture,out n)&&IsQuest(n),"无效扩展任务编号 "+v);
  return uint.Parse(Convert.ToString(v,CultureInfo.InvariantCulture),CultureInfo.InvariantCulture);
 }
 class AuthorCategories {
  public string fallback;
  public Dictionary<uint,string> quests=new Dictionary<uint,string>();
  public static AuthorCategories Parse(string text){
   var row=Json.DeserializeObject(text.TrimStart('\ufeff')) as Row;
   Need(row!=null&&row.Keys.All(k=>k=="default"||k=="quests"),"quest-category.json 仅支持 default / quests");
   var result=new AuthorCategories();
   object d;if(row.TryGetValue("default",out d))result.fallback=CategoryKey(d);
   object q;if(row.TryGetValue("quests",out q)){
    var map=q as Row;Need(map!=null,"quests 需为任务编号→作品的对象");
    foreach(var p in map){uint n;Need(uint.TryParse(p.Key,NumberStyles.None,CultureInfo.InvariantCulture,out n)&&IsQuest(n),"作者声明只能指定扩展任务 "+p.Key);result.quests.Add(n,CategoryKey(p.Value));}
   }
   Need(result.fallback!=null||result.quests.Count>0,"空的作者类别声明");
   return result;
  }
 }
 class QuestCandidate {
  public uint id; public string owner,rel,author,detail,evidence;
  public bool declared, conflict,direct;
  public string Identity{get{return owner+"\t"+id.ToString(CultureInfo.InvariantCulture)+"\t"+rel;}}
 }
 static IEnumerable<QuestCandidate> QuestRows(string owner,string rel,string path){
  if(rel.StartsWith(TableRoot+@"quest\",StringComparison.OrdinalIgnoreCase)&&Eq(P.GetExtension(rel),".json")){
   var body=Json.DeserializeObject(File.ReadAllText(path));var root=body as Row;
   object rows=body;if(root!=null){Need(root.TryGetValue("quests",out rows),"未知任务登记格式 "+rel);}
   var list=rows as object[];Need(list!=null,"未知任务登记格式 "+rel);
   foreach(var v in list){
    var q=v as Row;Need(q!=null&&q.ContainsKey("quest_id"),"缺少任务编号 "+rel);
    uint id=QuestNumber(q["quest_id"]);
    object star,cat;string detail="任务登记";
    if(q.TryGetValue("star",out star)&&q.TryGetValue("category",out cat))detail+=" / "+cat+" "+star;
    object species;if(q.TryGetValue("required_species",out species)){
      var values=species as object[];detail+=" / 物种 "+(values==null?Convert.ToString(species):String.Join(",",values.Select(x=>Convert.ToString(x))));
    }
    yield return new QuestCandidate{id=id,owner=owner,rel=rel,declared=true,detail=detail,evidence=Hash(path)};
   }
  } else {
   var m=Regex.Match(rel,@"^romfs\\nativeNX\\loc\\arc\\quest\\q(\d+)\.arc$",RegexOptions.IgnoreCase);
   uint id;if(m.Success&&uint.TryParse(m.Groups[1].Value,out id)&&IsQuest(id))
    yield return new QuestCandidate{id=id,owner=owner,rel=rel,detail="任务资源候选（注册需游戏核实）",evidence=Hash(path)};
  }
 }
 static List<QuestCandidate> Consolidate(IEnumerable<QuestCandidate> rows){
  var result=new List<QuestCandidate>();
  foreach(var g in rows.GroupBy(x=>x.id)){
   var items=g.ToArray();var declarations=items.Where(x=>x.declared).ToArray();
   // Repeated resources in the same owner are not a second declaration.
   // A same-number declaration from another owner or duplicate declaration is ambiguous.
   var row=declarations.Length>0?declarations[0]:items[0];
   // Existing manager dependency: zz-dongshu-workshop-edits is an intentional
   // resource-only overlay of 8-dongshu-ahtal-challenge. It is not a second task.
   bool intentional=declarations.Length==1&&Eq(row.owner,"8-dongshu-ahtal-challenge")&&items.All(x=>Eq(x.owner,row.owner)||!x.declared&&Eq(x.owner,"zz-dongshu-workshop-edits"));
   row.conflict=items.Any(x=>x.conflict)||declarations.Length>1||items.Select(x=>x.owner).Distinct(CI).Count()>1&&!intentional;
   if(row.conflict)row.detail="冲突： "+String.Join(" / ",items.Select(x=>x.owner+" "+x.rel).Distinct(CI));
   result.Add(row);
  }
  return result.OrderBy(x=>x.owner,CI).ThenBy(x=>x.id).ToList();
 }
 static IEnumerable<QuestCandidate> QuestFiles(string root,string owner){
  string table=P.Combine(root,TableRoot,"quest");
  if(Directory.Exists(table))foreach(var p in Walk(table).Where(x=>Eq(P.GetExtension(x),".json")))
   foreach(var r in QuestRows(owner,p.Substring(root.Length+1),p))yield return r;
  string arc=P.Combine(root,@"romfs\nativeNX\loc\arc\quest");
  if(Directory.Exists(arc))foreach(var p in Walk(arc).Where(x=>Eq(P.GetExtension(x),".arc")))
   foreach(var r in QuestRows(owner,p.Substring(root.Length+1),p))yield return r;
 }
 static Dictionary<string,string> ReadCategoryMap(string file){
  var result=new Dictionary<string,string>(CI);
  if(!File.Exists(file))return result;
  foreach(var l in File.ReadLines(file)){
   var a=l.Split('\t');Need(a.Length==4,"分类记录损坏 "+file);
   result.Add(String.Join("\t",a.Take(3)),CategoryKey(a[3]));
  }
  return result;
 }
 string UserCategoryFile {get{return P.Combine(settings,"quest-user-categories.tsv");}}
 string AuthorCategoryFile {get{return P.Combine(settings,"quest-author-categories.tsv");}}
 static string CategoryLabel(string key){int i=Array.IndexOf(CatKeys,key);return i>=0?CatNames[i]:"未分类";}
 Dictionary<string,string> UserCategories=new Dictionary<string,string>(CI), SavedAuthors=new Dictionary<string,string>(CI);
 void SaveCategoryMap(string file,Dictionary<string,string> map){
  Save(file,map.OrderBy(x=>x.Key,CI).Select(x=>x.Key+"\t"+x.Value));
 }
 void LoadCategories(){
  UserCategories=ReadCategoryMap(UserCategoryFile);SavedAuthors=ReadCategoryMap(AuthorCategoryFile);
 }
 // A metadata file can only assign IDs with a declaration or resource in its own
 // package. Explicit author ID wins over its default; conflict/other package IDs rejected.
 static Dictionary<string,string> AuthorAssignments(AuthorCategories a,List<QuestCandidate> rows){
  Need(rows.All(x=>!x.conflict),"作者声明范围内存在任务号冲突");
  Need(a.quests.Keys.All(n=>rows.Any(x=>x.id==n)),"quest-category.json 包含不属于该 Mod 的任务编号");
  var result=new Dictionary<string,string>(CI);
  foreach(var row in rows){
   string v;if(!a.quests.TryGetValue(row.id,out v))v=a.fallback;
   if(v!=null)result[row.Identity]=v;
  }
  return result;
 }

 static uint DirectId(string rel){
  if(!Eq(P.GetDirectoryName(rel),DirectCategoryDir))return 0;
  uint id;Need(Eq(P.GetExtension(rel),".json")&&uint.TryParse(P.GetFileNameWithoutExtension(rel),NumberStyles.None,CultureInfo.InvariantCulture,out id)&&IsQuest(id),"无效作者类别文件 "+rel);
  return uint.Parse(P.GetFileNameWithoutExtension(rel),CultureInfo.InvariantCulture);
 }
 static string ReadDirect(string path){
  Need(new FileInfo(path).Length<=1024,"作者类别文件过大 "+path);
  var d=Json.DeserializeObject(File.ReadAllText(path).TrimStart('\ufeff')) as Row;
  Need(d!=null&&d.Count==1&&d.ContainsKey("source"),"作者类别文件只允许 source "+path);
  return CategoryKey(d["source"]);
 }
 static void DirectFor(List<QuestCandidate> rows,string root,Func<string,string> owner,bool flat=false){
  string dir=P.Combine(root,DirectCategoryDir);
  if(!Directory.Exists(dir))return;
  foreach(string path in Walk(dir)){
   string rel=path.Substring(root.Length+1);
   uint id=DirectId(rel);Need(id!=0,"作者声明目录不支持子目录 "+rel);
   string group=owner(rel);
   var matches=rows.Where(x=>x.id==id&&(Eq(x.owner,group)||flat&&group=="外部文件")&&!x.conflict).ToArray();
   if(matches.Length!=1)continue; // runtime still only consumes actual registered IDs
   var q=matches[0];Need(!q.direct,"重复作者类别 "+id);
   q.author=ReadDirect(path);q.direct=true;
  }
 }
 static string CatPrefix(string p){return p.TrimEnd('\\','/');}
 static bool UnderPrefix(string filePrefix,string metaPrefix){
  filePrefix=CatPrefix(filePrefix);metaPrefix=CatPrefix(metaPrefix);
  return metaPrefix.Length==0||Eq(filePrefix,metaPrefix)||filePrefix.StartsWith(metaPrefix+"\\",StringComparison.OrdinalIgnoreCase);
 }
 Dictionary<string,string> IncomingAuthors(Incoming input,Dictionary<string,List<SourceFile>> groups){
  var result=new Dictionary<string,string>(CI);
  foreach(var meta in input.categoryMetadata){
   var rows=Consolidate(groups.SelectMany(g=>g.Value.Where(f=>UnderPrefix(f.prefix,meta.Key)).SelectMany(f=>QuestRows(g.Key,f.rel,f.temp))));
   // Default applies to exactly one package with tasks, not a wrapper spanning separate mods.
   if(meta.Value.fallback!=null)Need(rows.Select(x=>x.owner).Distinct(CI).Count()==1,"默认任务类别应放在单个 Mod 根目录，不能跨包。");
   foreach(var p in AuthorAssignments(meta.Value,rows)){
    Need(!result.ContainsKey(p.Key),"重叠作者类别声明 "+p.Key);
    result.Add(p.Key,p.Value);
   }
  }
  foreach(var group in groups){
   var candidates=Consolidate(group.Value.SelectMany(f=>QuestRows(group.Key,f.rel,f.temp)));
   foreach(var f in group.Value.Where(f=>Eq(P.GetDirectoryName(f.rel),DirectCategoryDir))){
    uint id=DirectId(f.rel);Need(id!=0&&candidates.Any(q=>q.id==id&&!q.conflict),"作者类别指定不属于该包的任务 "+f.rel);
    ReadDirect(f.temp);
   }
  }
  return result;
 }
 void SaveIncomingAuthors(Dictionary<string,string> author){
  if(author.Count==0)return;
  foreach(var p in author)SavedAuthors[p.Key]=p.Value;
  SaveCategoryMap(AuthorCategoryFile,SavedAuthors);
 }
 List<QuestCandidate> ActiveQuestRows(){
  var rows=new List<QuestCandidate>();
  var author=new Dictionary<string,string>(CI);
  if(mode==0){
   foreach(var root in Directory.GetDirectories(roots[0])){
    Need(!Link(root),"无法检查目录链接 "+root);
    var local=Consolidate(QuestFiles(root,P.GetFileName(root)));
    string f=P.Combine(root,"quest-category.json");
    if(File.Exists(f)){
     Need(!Link(f),"作者类别文件链接 "+f);
     foreach(var p in AuthorAssignments(AuthorCategories.Parse(File.ReadAllText(f)),local))author[p.Key]=p.Value;
    }
    DirectFor(local,root,rel=>P.GetFileName(root));
    rows.AddRange(local);
   }
  }else{
   string root=roots[1];
   foreach(var r in QuestFiles(root,"")){
    string owner=OwnerOf(r.rel);
    // Unknown Switch files are distinguishable by their relative evidence file.
    r.owner=owner=="外部文件"?"外部文件":owner;rows.Add(r);
   }
   rows=Consolidate(rows);DirectFor(rows,root,OwnerOf,true);
  }
  var combined=Consolidate(rows);
  foreach(var row in combined){
   if(row.conflict||row.direct)continue;
   string v;if(author.TryGetValue(row.Identity,out v)||SavedAuthors.TryGetValue(row.Identity,out v))row.author=v;
  }
  return combined;
 }
 string EffectiveCategory(QuestCandidate row){
  string v;return UserCategories.TryGetValue(row.Identity,out v)?v:row.author;
 }
 string ReasonCategory(QuestCandidate row){
  if(row.conflict)return "编号冲突，不导出";
  if(UserCategories.ContainsKey(row.Identity))return "玩家设置";
  if(row.author!=null)return row.direct?"作者直接声明":"作者根声明";
  return "未分类";
 }
 string CategoryTarget(){return Target(CategoryBundle,CategoryRel);}

 void ExportCategories(List<QuestCandidate> rows){
  CheckBusy();
  int conflicts=rows.Count(x=>x.conflict);
  rows=rows.Where(x=>!x.conflict).ToList();
  // Aggregate holds PLAYER overrides only. Direct author per-ID declarations
  // always retain authority over generated per-ID fallback metadata.
  var list=rows.Where(x=>UserCategories.ContainsKey(x.Identity)).OrderBy(x=>x.id)
   .Select(x=>new {quest_id=x.id,source=EffectiveCategory(x)}).ToArray();
  // Only explicit root declarations enter generated-v2. A player's choice
  // lives exclusively in the aggregate; clearing it cannot leave a duplicate.
  var declaredAuthors=rows.Where(x=>!x.direct&&x.author!=null).OrderBy(x=>x.id).ToArray();
  string temp=P.Combine(P.GetTempPath(),"GU-quest-categories-"+Guid.NewGuid().ToString("N"));
  Directory.CreateDirectory(temp);
  try{
   var wanted=new Dictionary<string,string>(CI);
   wanted.Add(CategoryRel,Json.Serialize(new {version=1,quests=list}));
   foreach(var row in declaredAuthors)wanted.Add(P.Combine(GeneratedCategoryDir,row.id+".json"),Json.Serialize(new {source=row.author}));
   var changes=new List<Change>();
   var rev=new Revision{id=CategoryBundle,source="玩家及作者任务分类",tag="2",deps=new string[0]};
   foreach(var pair in wanted){
    string dest=Target(CategoryBundle,pair.Key);
    if(mode==0)foreach(var d in Directory.GetDirectories(roots[0])){
     string q=P.Combine(d,pair.Key);if(!Eq(q,dest))Need(!File.Exists(q),"其他 Mod 已占用分类文件 "+q);
    }
    if(mode==1)Need(!bundles.Values.Any(g=>!Eq(g.id,CategoryBundle)&&g.files.Any(part=>Eq(part.rel,pair.Key))),"其他包占用私有类别路径 "+pair.Key);
    string f=P.Combine(temp,rev.hashes.Count.ToString());File.WriteAllText(f,pair.Value,new UTF8Encoding(false));
    Need(File.ReadAllText(f)==pair.Value,"分类文件回读失败");
    var h=Hash(f);var old=Actual(dest);rev.hashes.Add(pair.Key,h);
    if(h!=old)changes.Add(new Change{id=CategoryBundle,rel=pair.Key,input=f,before=old,after=h});
   }
   // Remove old inferred metadata and stale new author claims only from
   // the manager's private directories; never touch direct author or game saves.
   foreach(var generatedDir in new[]{OldGeneratedCategoryDir,GeneratedCategoryDir}){
    string generated=Target(CategoryBundle,generatedDir);
    if(!Directory.Exists(generated))continue;
    foreach(var f in Walk(generated)){
     string rel=generatedDir+"\\"+f.Substring(generated.Length+1);
     if(wanted.ContainsKey(rel))continue;
     uint id;Need(Eq(P.GetExtension(f),".json")&&uint.TryParse(P.GetFileNameWithoutExtension(f),out id)&&IsQuest(id),"私有类别目录存在未知文件 "+f);
     Need(Eq(P.GetDirectoryName(rel),generatedDir),"私有类别目录存在额外文件 "+f);
     if(mode==1)Need(!bundles.Values.Any(g=>!Eq(g.id,CategoryBundle)&&g.files.Any(part=>Eq(part.rel,rel))),"其他包占用私有类别路径 "+rel);
     changes.Add(new Change{id=CategoryBundle,rel=rel,before=Hash(f),after=""});
    }
   }
   if(changes.Count==0){MessageBox.Show(this,"本端分类文件已一致。");return;}
   if(!Confirm("写入 "+(mode==0?pc:sd)+" 独立任务分类：玩家覆盖 "+list.Length+" 条，作者根声明 "+declaredAuthors.Length+" 条；清理旧/失效生成项 "+changes.Count(x=>x.after=="")+" 条；跳过冲突 "+conflicts+" 条。作者直接声明及游戏内分类不改。"))return;
   Commit("扩展任务分类",changes,new List<Revision>{rev},new Space());
   foreach(var f in rev.hashes)Need(Actual(Target(CategoryBundle,f.Key))==f.Value,"分类写入回读不一致 "+f.Key);
   foreach(var f in changes.Where(x=>x.after==""))Need(Actual(Target(CategoryBundle,f.rel))=="","分类清理回读失败 "+f.rel);
   MessageBox.Show(this,"本端分类文件已保存并校验。重新进入集会所柜台即可读取。");
  }finally{foreach(var f in Directory.GetFiles(temp))File.Delete(f);Directory.Delete(temp);}
 }
 void ExportBoth(){
  Need(Directory.Exists(roots[0])&&Directory.Exists(roots[1]),"请先连接 PC 与 Switch 安装目录。");
  int saved=mode;
  var origin=ActiveQuestRows().Where(x=>!x.conflict&&UserCategories.ContainsKey(x.Identity)).ToArray();
  try{for(int i=0;i<2;i++){
   view.SelectedIndex=i;RefreshAll();var local=ActiveQuestRows();
   foreach(var q in local.Where(x=>!x.conflict)){
    var peer=origin.FirstOrDefault(x=>x.id==q.id&&Eq(x.rel,q.rel)&&x.evidence==q.evidence);
    if(peer==null||Eq(peer.Identity,q.Identity))continue;
    // PC/Switch package directory names may differ: copy only if exact source file
    // and path evidence prove this is the same quest. Never override an explicit
    // different choice silently.
    string v;if(!UserCategories.TryGetValue(q.Identity,out v))UserCategories[q.Identity]=UserCategories[peer.Identity];
    else Need(v==UserCategories[peer.Identity],"双端已有不同玩家类别，请先核对任务 "+q.id);
   }
   SaveCategoryMap(UserCategoryFile,UserCategories);ExportCategories(local);
  }}
  finally{view.SelectedIndex=saved;RefreshAll();}
 }
 HashSet<string>[] seenCategories={new HashSet<string>(CI),new HashSet<string>(CI)};
 bool categoryDialog,categoryQueued,categoryBusy;
 void QueueCategoryPrompt(){
  if(categoryQueued||categoryDialog||categoryBusy||!IsHandleCreated||mode<0||mode>1||errors[mode]!=""||!Directory.Exists(roots[mode]))return;
  categoryQueued=true;
  BeginInvoke(new Action(()=>{categoryQueued=false;if(categoryDialog||categoryBusy||mode<0||mode>1||errors[mode]!=""||!Directory.Exists(roots[mode]))return;
   Run(()=>ShowCategories(true));}));
 }
 void ShowCategories(bool automatic){
  if(categoryDialog)return;
  Need(mode>=0&&mode<2,"先选择安装平台。");ValidateRoot();
  var current=ActiveQuestRows();
  var unseen=current.Where(x=>!seenCategories[mode].Contains(x.Identity)&&!x.conflict&&EffectiveCategory(x)==null).ToArray();
  foreach(var x in current)seenCategories[mode].Add(x.Identity);
  if(automatic&&unseen.Length==0)return;
  categoryDialog=true;
  try{using(var dlg=new Form{Text="扩展任务分类 · "+(mode==0?pc:sd),Width=1180,Height=680,StartPosition=FormStartPosition.CenterParent,Font=Font}){
   var table=new DataGridView{Dock=DockStyle.Fill,RowHeadersVisible=false,AllowUserToAddRows=false,AllowUserToDeleteRows=false,MultiSelect=true,SelectionMode=DataGridViewSelectionMode.FullRowSelect,AutoSizeColumnsMode=DataGridViewAutoSizeColumnsMode.Fill};
   foreach(var label in new[]{"任务 ID","所属 Mod","证据","生效类别","来源"})table.Columns.Add(new DataGridViewTextBoxColumn{HeaderText=label,ReadOnly=true});
   var choices=new[]{FollowAuthor}.Concat(CatNames).ToArray();
   var col=new DataGridViewComboBoxColumn{HeaderText="玩家覆盖"};col.Items.AddRange(choices);table.Columns.Add(col);
   var rows=automatic?unseen:current.ToArray();
   // A conflict is visible in manual mode, never editable or exported.
   foreach(var q in rows){
    int i=table.Rows.Add(q.id,q.owner,q.detail,CategoryLabel(EffectiveCategory(q)),ReasonCategory(q),UserCategories.ContainsKey(q.Identity)?CategoryLabel(UserCategories[q.Identity]):FollowAuthor);
    table.Rows[i].Tag=q;if(q.conflict)table.Rows[i].ReadOnly=true;
   }
   var bar=new FlowLayoutPanel{Dock=DockStyle.Bottom,Height=58,Padding=new Padding(5)};
   var combo=new ComboBox{DropDownStyle=ComboBoxStyle.DropDownList,Width=140};combo.Items.AddRange(choices);combo.SelectedIndex=0;bar.Controls.Add(combo);
   Btn(bar,"批量应用选中",140,()=>{foreach(DataGridViewRow r in table.SelectedRows)if(!r.ReadOnly)r.Cells[5].Value=combo.SelectedItem;});
   Action save=()=>{
    table.EndEdit();
    foreach(DataGridViewRow row in table.Rows){
      var q=(QuestCandidate)row.Tag;if(q.conflict)continue;var val=Convert.ToString(row.Cells[5].Value);
      if(val==FollowAuthor)UserCategories.Remove(q.Identity);
      else {int i=Array.IndexOf(CatNames,val);Need(i>=0,"无效的来源选择");UserCategories[q.Identity]=CatKeys[i];}
    }
    SaveCategoryMap(UserCategoryFile,UserCategories);
   };
   Btn(bar,"保存选择",104,()=>{save();dlg.Close();},true);
   Btn(bar,"保存并写入本端",150,()=>{save();ExportCategories(ActiveQuestRows());dlg.Close();},true);
   Btn(bar,"保存并同步双端",155,()=>{save();ExportBoth();dlg.Close();});
   var note=new Label{Text="先按 Ctrl/Shift 多选，批量应用。跟随作者：无作者声明则未分类。游戏内玩家分类优先，未登记资源仅作候选。",Dock=DockStyle.Top,Height=34};
   dlg.Controls.Add(table);dlg.Controls.Add(bar);dlg.Controls.Add(note);dlg.ShowDialog(this);
  }}finally{categoryDialog=false;}
 }
}
