using System;
using System.IO;
using System.Collections.Generic;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows.Forms;
using P=System.IO.Path;

partial class Manager {
 Button uninstall,undo;
 const string sdk="0-mhgu-sdk";
 IEnumerable<Entry> Current(){return all.Where(x=>x.kind==(mode==0?pc:sd));}
 bool IsParked(string id){return Current().Any(x=>Eq(x.group,id)&&x.off)||(mode==0&&Directory.Exists(P.Combine(Park(roots[0],0),id)));}
 string LocalId(string id){return mode==0&&id=="shared-scroll"?"9-dongshu-sunbreak-ls":id;}
 string[] Dependencies(string id){
  var deps=new HashSet<string>(CI);
  Package pkg;Revision rec;
  if(bundles.TryGetValue(id,out pkg))foreach(string k in pkg.deps){
   if(mode==0&&id=="9-dongshu-sunbreak-hh"&&k=="shared-scroll")continue;
   deps.Add(LocalId(k));
  }
  if(mode==0&&id=="zz-dongshu-workshop-edits")deps.Add("8-dongshu-ahtal-challenge");
  if(ledger[mode].TryGetValue(id,out rec))deps.UnionWith(rec.deps);
  deps.Remove(id);return deps.ToArray();
 }
 bool Active(string id){
  if(mode==1&&bundles.ContainsKey(id))return Live(bundles[id]);
  return Current().Any(x=>!x.off&&Eq(x.group,id));
 }
 void GuardRemoval(string id,string[] together){

  if(mode==0&&Eq(id,"9-dongshu-sunbreak-ls")&&Active("9-dongshu-sunbreak-hh")&&!together.Contains("9-dongshu-sunbreak-hh",CI))
   throw new IOException("狩猎笛在用此目录的双书菜单，请保留联合包。");
  var users=Current().Where(x=>!x.off&&!together.Contains(x.group,CI)&&Dependencies(x.group).Contains(id,CI)).Select(x=>x.cn).Distinct().ToList();
  if(mode==1&&bundles.ContainsKey(id)){
   foreach(string b in Blockers(bundles[id]))if(!together.Any(y=>bundles.ContainsKey(y)&&LabelFor(bundles[y])==b))users.Add(b);
  }
  Need(users.Count==0,"仍有依赖方，操作已停止。\n"+String.Join("、",users.Distinct()));
 }
 void CheckDependency(string id){
  Need(Active(id)&&!IsParked(id),"请先完整启用前置 "+id);
  if(mode==1){
   Need(bundles.ContainsKey(id),"前置没有登记 "+id);
   foreach(var f in bundles[id].files)CheckContent(f,LocationOf(f,false));
  }else{
   var rows=Current().Where(e=>Eq(e.group,id)&&!e.off).ToArray();
   Need(rows.Length>0,"缺少前置 "+id);
   if(bundles.ContainsKey(id))foreach(var f in bundles[id].files.Where(f=>f.users.Length==1))
    Need(File.Exists(Target(id,f.rel)),"前置不完整 "+id+" / "+f.rel);
   Revision r;if(ledger[0].TryGetValue(id,out r))foreach(var pair in r.hashes)Need(Actual(Target(id,pair.Key))==pair.Value,"前置有变动 "+id);
  }
 }
 void CheckPC(Entry e){
  if(!e.off){GuardRemoval(e.group,new[]{e.group});return;}
  foreach(string d in Dependencies(e.group))CheckDependency(d);
  foreach(var path in Walk(e.unit)){
   string rel=path.Substring(e.unit.Length+1);
   if(!rel.StartsWith(@"romfs\nativeNX\",StringComparison.OrdinalIgnoreCase))continue;
   foreach(var dir in Directory.GetDirectories(roots[0])){
    var other=P.Combine(dir,rel);
    if(File.Exists(other)&&!Eq(e.group,"zz-dongshu-workshop-edits"))Need(Hash(path)==Hash(other),"资源冲突 "+other);
   }
  }
 }
 string ExistingOwner(SourceFile f){
  var rows=Current().Where(x=>Eq(x.file,P.GetFileName(f.rel))).ToArray();
  Need(rows.Length<=1,"存在多份同名插件 "+f.rel);
  Package g;
  if(rows.Length==1){
   Need(rows[0].issue!="未登记"&&rows[0].issue!="版本待核","旧插件来源不明，无法覆盖 "+f.rel);
   return rows[0].group;
  }
  return owners.TryGetValue(P.GetFileName(f.rel),out g)?LocalId(g.id):null;
 }
 string GroupHint(string prefix,string origin){
  string slug=P.GetFileName(prefix);
  if(String.IsNullOrEmpty(slug)||Eq(slug,title)||Eq(slug,"mods")||Eq(slug,"plugins"))slug=P.GetFileNameWithoutExtension(origin);
  slug=Regex.Replace(slug,@"(?i)[-_. ]+(?:v|r)?\d+(?:\.\d+)*$","");
  return Leaf("local-"+(slug.Length>60?slug.Substring(0,60):slug));
 }
 Dictionary<string,List<SourceFile>> SplitInput(Incoming input){
  var result=new Dictionary<string,List<SourceFile>>(CI);
  foreach(var batch in input.files.GroupBy(x=>x.prefix,CI)){
   var plugins=batch.Where(x=>x.plugin).ToList();
   var groups=plugins.Select(ExistingOwner).Where(x=>x!=null).Distinct(CI).ToList();
   string fallback=plugins.Count==1?"local-"+P.GetFileNameWithoutExtension(plugins[0].rel):GroupHint(batch.Key,input.origin);
   if(groups.Count==0&&plugins.Count==0&&bundles.ContainsKey(P.GetFileName(batch.Key)))groups.Add(P.GetFileName(batch.Key));
   foreach(var f in batch){
    string id=f.plugin?ExistingOwner(f):null;
    if(id==null&&!f.plugin){
     var candidates=bundles.Values.Where(g=>g.files.Any(q=>Eq(q.rel,f.rel))).Select(g=>LocalId(g.id)).Distinct(CI).ToList();
     var matching=candidates.Intersect(groups,CI).ToList();
     if(matching.Count>1){
      Need(matching.All(k=>bundles[k].files.Any(q=>Eq(q.rel,f.rel)&&q.hashes.Contains(f.hash))),"共用资源版本冲突 "+f.rel);
      id=matching[0];
     }else if(matching.Count==1)id=matching[0];
     else if(groups.Count==0&&plugins.Count==0&&candidates.Count==1)id=candidates[0];
    }
    if(id==null){
     Need(groups.Count<=1,"多个 Mod 共用一个目录，无法确认归属 "+f.rel);
     id=groups.Count==1?groups[0]:fallback;
    }
    Leaf(id);List<SourceFile> list;
    if(!result.TryGetValue(id,out list))result.Add(id,list=new List<SourceFile>());
    Need(!list.Any(x=>Eq(x.rel,f.rel)),"输入内路径重复 "+f.rel);
    list.Add(f);
   }
  }
  return result;
 }
 static string OriginTag(string origin){
  var m=Regex.Match(origin,@"(?i)(?:^|[-_ ])((?:v|r)\d+(?:\.\d+)*|\d+\.\d+(?:\.\d+)*)(?=[-_ .]|$)");
  return m.Success?m.Groups[1].Value:"";
 }
 static bool UsesSdk(SourceFile f){
  if(!f.plugin)return f.rel.StartsWith(@"romfs\nativeNX\table\",StringComparison.OrdinalIgnoreCase);
  Need(new FileInfo(f.temp).Length<67108864,"插件过大 "+f.rel);
  return Encoding.ASCII.GetString(File.ReadAllBytes(f.temp)).Contains("mhgu::");
 }
 void ForeignPath(string id,SourceFile f){
  if(mode==0){
   foreach(var dir in Directory.GetDirectories(roots[0]).Concat(Directory.Exists(Park(roots[0],0))?Directory.GetDirectories(Park(roots[0],0)):new string[0])){
    if(Eq(P.GetFileName(dir),id))continue;
    var p=P.Combine(dir,f.rel);
    if(File.Exists(p))Need(!f.plugin&&Hash(p)==f.hash,"其他 Mod 已占用 "+p);
   }
  }else{
   foreach(var other in bundles.Values.Where(x=>!Eq(x.id,id))){
    var part=other.files.FirstOrDefault(x=>Eq(x.rel,f.rel));
    if(part!=null)Need(!f.plugin&&part.hashes.Contains(f.hash)&&((part.users.Contains(id,CI))||Actual(Target(id,f.rel))==f.hash),"其他包已登记该路径 "+other.id+" / "+f.rel);
   }
   var off=P.Combine(Park(roots[1],1),f.plugin?P.GetFileName(f.rel):f.rel);
   Need(!File.Exists(off),"停用区已有此文件，请先恢复 "+f.rel);
  }
  if(f.plugin)Need(!Current().Any(x=>x.hash==f.hash&&!Eq(x.file,P.GetFileName(f.rel))),"其他名称的同一插件已存在 "+f.rel);
 }
 void Install(string path){
  Need(mode>=0&&mode<2,"请先选择安装端。");
  categoryBusy=true;try{string priorRoot=roots[mode];RefreshAll();Need(Eq(priorRoot,roots[mode]),"目标盘发生变化，重新选择后再安装。");
  CheckBusy();UseWaitCursor=true;
  if(mode==0){owners.Clear();names.Clear();bundles.Clear();LoadPackages();}
  using(var input=new Incoming()){
   input.Read(path);
   var groups=SplitInput(input);
   var categoryAuthors=IncomingAuthors(input,groups);
   if(mode==0&&groups.ContainsKey("9-dongshu-sunbreak-hh")&&!groups.ContainsKey("9-dongshu-sunbreak-ls"))
    Need(Current().Any(x=>!x.off&&Eq(x.file,"gu_scroll_manager.nro")),"此狩猎笛包需要双书菜单，请拖入联合包。");
   var plan=new List<Change>();var states=new List<Revision>();var replaced=new HashSet<string>(CI);
   var ids=PrepareIds(groups);
   foreach(var item in groups){
    string id=item.Key;var data=item.Value;
    Need(!IsParked(id),"请先启用已停用的包 "+id);
    Revision old;ledger[mode].TryGetValue(id,out old);
    Package pkg;bundles.TryGetValue(id,out pkg);
    bool existing=Active(id);
    var deps=Dependencies(id).ToList();
    if(id!=sdk&&data.Any(UsesSdk)&&!deps.Contains(sdk))deps.Add(sdk);
    if(mode==0&&Eq(id,"9-dongshu-sunbreak-ls")&&!existing)
     Need(data.Any(f=>Eq(P.GetFileName(f.rel),"gu_scroll_manager.nro")),"重编版太刀包缺少双书菜单。");
    foreach(var requirement in input.requires){
     string k=LocalId(requirement);
     if(Eq(P.GetExtension(k),".nro")){
      var row=Current().FirstOrDefault(e=>Eq(e.file,k));
      string incoming=groups.Where(y=>y.Value.Any(f=>f.plugin&&Eq(P.GetFileName(f.rel),k))).Select(y=>y.Key).FirstOrDefault();
      Need(row!=null||incoming!=null,"缺少前置 "+k);
      k=row!=null?row.group:incoming;
     }
     Need(k.IndexOf(',')<0&&!Eq(k,id),"无效的前置 "+k);
     if(!deps.Contains(k,CI))deps.Add(k);
    }
    foreach(var ext in data.Where(f=>Eq(P.GetExtension(f.rel),".ext")&&new FileInfo(f.temp).Length==369)){
     byte[] b=File.ReadAllBytes(ext.temp);
     if(BitConverter.ToSingle(b,0)!=203f)continue;
     string stage=@"romfs\nativeNX\arc\stage\m"+b[20].ToString("D2")+"d\\";
     foreach(var provider in bundles.Values.Where(q=>q.id!=id&&q.files.Any(f=>f.rel.StartsWith(stage,StringComparison.OrdinalIgnoreCase))))
      if(!deps.Contains(provider.id))deps.Add(provider.id);
    }
    foreach(var dep in deps)if(!groups.ContainsKey(dep))CheckDependency(dep);
    var state=new Revision{id=id,tag=input.version!=""?input.version:OriginTag(input.origin),source=input.origin,deps=deps.ToArray()};
    if(old!=null)foreach(var pair in old.hashes){
     Need(Actual(Target(id,pair.Key))==pair.Value,"现装文件已改变 "+pair.Key);
     state.hashes.Add(pair.Key,pair.Value);
    }
    if(pkg!=null){
     foreach(var f in pkg.files){
      if(mode==0&&f.users.Length>1&&!File.Exists(Target(id,f.rel)))continue;
      if(data.Any(x=>Eq(x.rel,f.rel)))continue;
      if(f.users.Length>1&&input.files.Any(x=>Eq(x.rel,f.rel)&&f.hashes.Contains(x.hash)))continue;
      string h=Actual(Target(id,f.rel));
      Need(h!=""&&(mode==0||f.hashes.Contains(h)),"该包还需要 "+id+" / "+f.rel+"，请拖入完整包。");
     }
    }
    if(mode==0&&existing&&old==null){
     foreach(var file in Walk(P.Combine(roots[0],id))){
      var rel=file.Substring(P.Combine(roots[0],id).Length+1);
      if(rel.StartsWith(@"romfs\nativeNX\",StringComparison.OrdinalIgnoreCase))state.hashes[Payload(rel)]=Hash(file);
     }
     Need(data.Any(x=>x.plugin&&File.Exists(Target(id,x.rel)))||pkg!=null,"目录已存在，无法确认归属 "+id);
    }
    int start=plan.Count;
    foreach(var f in data){
     ForeignPath(id,f);
     var dest=Target(id,f.rel);string h=Actual(dest);
     var part=pkg==null?null:pkg.files.FirstOrDefault(x=>Eq(x.rel,f.rel));
     if(part!=null&&part.users.Length>1){
      Need(part.hashes.Contains(f.hash)&&(h==""||h==f.hash),"共享文件不同 "+f.rel);
      if(h==f.hash)continue;
     }
     if(mode==1&&part==null&&h==f.hash&&!f.plugin&&bundles.Values.Any(y=>y.files.Any(x=>Eq(x.rel,f.rel)&&x.hashes.Contains(h)))){
      state.hashes[f.rel]=h;continue;
     }
     if(h!=""){
      bool owned=state.hashes.ContainsKey(f.rel)||part!=null&&(mode==0||part.hashes.Contains(h))||mode==0&&existing&&f.plugin;
      Need(owned,"未登记的同路径文件，保留原件 "+dest);
      if(h!=f.hash)replaced.Add(id);
     }
     state.hashes[f.rel]=f.hash;
     if(h!=f.hash)plan.Add(new Change{id=id,rel=f.rel,before=h,after=f.hash,input=f.temp});
    }
    if(plan.Count>start){
     if(existing){replaced.Add(id);}
     states.Add(state);
    }
   }
   foreach(var r in states){
    var seen=new HashSet<string>(CI);var queue=new Queue<string>(r.deps);
    while(queue.Count>0){
     string k=queue.Dequeue();Need(!Eq(k,r.id),"前置关系形成循环 "+r.id);
     if(!seen.Add(k))continue;
     var next=states.FirstOrDefault(y=>Eq(y.id,k));
     foreach(var dep in next==null?Dependencies(k):next.deps)queue.Enqueue(dep);
    }
   }
   foreach(var r in states.Where(x=>Active(x.id)))GuardRemoval(r.id,states.Select(x=>x.id).ToArray());
   var unique=new List<Change>();
   foreach(var batch in plan.GroupBy(x=>x.rel,CI)){
    Need(batch.Select(x=>x.after).Distinct().Count()==1,"本批存在相同路径的不同内容 "+batch.Key);
    if(mode==1)unique.Add(batch.First());else unique.AddRange(batch);
   }
   plan=unique;
   if(plan.Count==0){SaveIncomingAuthors(categoryAuthors);MessageBox.Show(this,"文件内容完全一致，无需更新。");return;}
   var target=mode==0?pc:sd;
   string label=target+"  "+input.origin+"  →  "+String.Join("、",states.Select(x=>x.id));
   if(replaced.Count>0&&!Confirm("更新现有 Mod 并保留旧版\n"+label+"\n替换 "+plan.Count(x=>x.before!="")+" 个文件，补充 "+plan.Count(x=>x.before=="")+" 个文件。未列出的资源保留。"))return;
   if(ids.changes.Count>0){
    string summary=String.Join("\n",ids.changes);
    if(!Confirm("安装副本将使用以下本地编号，保留已有存档编号。\n"+summary))return;
    label+="\n"+summary;
   }
   Commit(label,plan,states,ids);SaveIncomingAuthors(categoryAuthors);MessageBox.Show(this,"已安装并回读 "+plan.Count+" 个文件。\n"+label,"安装完成");
  }}finally{categoryBusy=false;RefreshAll();}
 }
 void RemoveSelected(){
  var e=selected;if(e==null)return;CheckBusy();string id=e.group;
  Need(!e.off&&!IsParked(id),"请先启用完整包再卸载。");
  GuardRemoval(id,new[]{id});
  var plan=new List<Change>();
  if(mode==1){
   Need(e.bundle!=null,"没有可靠的整包记录。");
   foreach(var f in e.bundle.files){
    if(f.users.Any(y=>!Eq(y,id)&&Live(bundles[y])))continue;
    Need(!File.Exists(LocationOf(f,true)),"停用区存在同名文件 "+f.rel);
    string p=Target(id,f.rel);CheckContent(f,p);
    plan.Add(new Change{id=id,rel=f.rel,before=Hash(p),after=""});
   }
  }else{
   Revision r;ledger[0].TryGetValue(id,out r);
   foreach(string file in Walk(e.unit)){
    string rel=Payload(file.Substring(e.unit.Length+1)),hash=Hash(file);
    if(r!=null&&!r.hashes.ContainsKey(rel))Need(bundles.ContainsKey(id)&&bundles[id].files.Any(f=>Eq(f.rel,rel)),"发现额外文件，保留原件 "+rel);
    if(r!=null&&r.hashes.ContainsKey(rel))Need(r.hashes[rel]==hash,"现装内容已变化 "+rel);
    plan.Add(new Change{id=id,rel=rel,before=hash,after=""});
   }
  }
  if(!Confirm("卸载整包 "+id+"\n将 "+plan.Count+" 个文件移入本端历史备份，保留其他包仍在使用的共用资源。"))return;
  try{UseWaitCursor=true;Commit("卸载 "+id,plan,new List<Revision>{new Revision{id=id,source="卸载",tag="",deps=new string[0]}},ScanIds());}finally{RefreshAll();}
 }
}
