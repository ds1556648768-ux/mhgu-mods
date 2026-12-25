using System;
using System.IO;
using System.IO.Compression;
using System.Drawing;
using System.Windows.Forms;
using System.Security.Cryptography;
using System.Linq;
using System.Text;
using System.Collections.Generic;
using System.Reflection;
using System.Diagnostics;
using P=System.IO.Path;
[assembly: AssemblyTitle("GU Mod 管理器")]
[assembly: AssemblyVersion("2.2.0.0")]
partial class Manager:Form {
 const string title="0100770008DD8000",nx=@"romfs\nativeNX\plugins",pc="重编版",sd="Switch",zip="交付包";
 static readonly string home=AppDomain.CurrentDomain.BaseDirectory, settings=P.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"GUModManager");
 static readonly Color navy=Color.FromArgb(25,43,62), teal=Color.FromArgb(0,114,108);
 string[] roots={P.Combine(home,@"MHGU-1.4-Test\Windows-MHGURecomp\mods"),"",P.Combine(home,"Switch-GU14")};
 class Entry{
  public string cn,info;public Package bundle;
  public string kind,file,hash,version,source,path,unit,group,issue="",other="",memo="";
  public bool off;
  public long size;
  public DateTime date;
  public string State{get{return kind==zip?"只读":off?"停用":"启用";}}
 }
 Dictionary<string,string[]> catalog=new Dictionary<string,string[]>(), notes=new Dictionary<string,string[]>();
 List<Entry> all=new List<Entry>();
 ComboBox view=new ComboBox(),filter=new ComboBox();
 TextBox search=new TextBox(),details=new TextBox();
 Label status=new Label(),location=new Label();
 DataGridView grid=new DataGridView();
 Button toggle,edit,import,inspect,finish;
 int mode{get{return view.SelectedIndex;}}
 Entry selected{get{return grid.CurrentRow==null?null:grid.CurrentRow.Tag as Entry;}}
 static bool Eq(string a,string b){return String.Equals(a,b,StringComparison.OrdinalIgnoreCase);}
 static string Plugins(string root){return P.Combine(root,nx);}
 static string Card(string root){return P.Combine(root,"atmosphere","contents",title);}
 static string Park(string root,int i){return i==0?P.Combine(P.GetDirectoryName(root),"GU-ModManager-disabled"):P.Combine(root,"GU-ModManager-disabled");}
 static string Digest(Stream s){using(var h=SHA256.Create())return BitConverter.ToString(h.ComputeHash(s)).Replace("-","").ToLowerInvariant();}
 static string Hash(string path){using(var f=File.OpenRead(path))return Digest(f);}
 static string FormatSize(long n){return n>=1048576?(n/1048576.0).ToString("0.00")+" MB":(n/1024.0).ToString("0.#")+" KB";}
 static bool Link(string p){return (File.GetAttributes(p)&FileAttributes.ReparsePoint)!=0;}
 static void ReadMap(TextReader reader, Dictionary<string,string[]> map){
  using(reader){string s;while((s=reader.ReadLine())!=null){var a=s.Split('\t');if(a.Length>=3)map[a[0]]=a.Skip(1).ToArray();}}
 }
 static string config{get{return P.Combine(settings,"roots.txt");}}
 static string meta{get{return P.Combine(settings,"labels.tsv");}}
 static void Save(string path,IEnumerable<string> lines){
  Directory.CreateDirectory(settings); string t=path+".tmp";File.WriteAllLines(t,lines,Encoding.UTF8);
  if(File.Exists(path))File.Replace(t,path,null);else File.Move(t,path);
 }
 void LoadSettings(){
  LoadPackages();LoadCategories();
  ReadMap(new StreamReader(Assembly.GetExecutingAssembly().GetManifestResourceStream("catalog")),catalog);
  if(File.Exists(meta))ReadMap(File.OpenText(meta),notes);
  if(File.Exists(config)){var a=File.ReadAllLines(config);if(a.Length==3)roots=a;}
 }
 void Detect(){
  var cards=DriveInfo.GetDrives().Where(x=>Directory.Exists(Plugins(Card(x.Name)))).ToArray();
  roots[1]=cards.Length==1?Card(cards[0].Name):"";
 }
 void Add(Entry e){
  string[] a;
  if(e.hash!=null){
   if(catalog.TryGetValue(e.hash,out a)){e.source=a[0];e.version=a[1];}
   if(notes.TryGetValue(e.hash,out a)){
    if(a[0]!="")e.version=a[0]+" *";if(a[1]!="")e.source=a[1]+" *";if(a.Length>=3)e.memo=a[2];
   }
   if(String.IsNullOrEmpty(e.version))e.version="构建 "+e.hash.Substring(0,10);
  }else e.version="—";
  if(String.IsNullOrEmpty(e.source))e.source=e.kind==sd?"来源未登记":e.group;
  Describe(e);
  Revision rev;
  if(e.kind!=zip&&ledger[e.kind==pc?0:1].TryGetValue(e.group,out rev)&&rev.hashes.Count!=0){
   if(e.hash==null||rev.hashes.Values.Contains(e.hash)){
    e.source=rev.source+" / "+e.source;
    if(rev.tag!=""&&!e.version.EndsWith("*"))e.version=rev.tag;
   }
  }
  all.Add(e);
 }
 void Disk(string dir,string group,bool off,bool isPc){
  var files=Directory.Exists(dir)?Directory.GetFiles(dir).Where(f=>Eq(P.GetExtension(f),".nro")).ToArray():new string[0];
  foreach(var f in files){
   var info=new FileInfo(f);
   Add(new Entry{kind=isPc?pc:sd,group=isPc?P.GetFileName(group):"nativeNX/plugins",file=info.Name,path=f,unit=isPc?group:f,hash=Hash(f),off=off,date=info.LastWriteTime,size=info.Length});
  }
  if(isPc&&files.Length==0){
   var d=new DirectoryInfo(group);Add(new Entry{kind=pc,group=d.Name,file="资源目录 / "+d.Name,path=group,unit=group,off=off,date=d.LastWriteTime,size=-1});
  }
 }
 void Scan(int i){
  var r=roots[i];if(!Directory.Exists(r))return;
  if(i==2){
   foreach(var z in Directory.GetFiles(r,"*.zip")){
    using(var arc=ZipFile.OpenRead(z)){
     foreach(var f in arc.Entries.Where(x=>x.FullName.StartsWith("atmosphere/contents/"+title+"/"+nx.Replace('\\','/')+"/",StringComparison.OrdinalIgnoreCase)&&Eq(P.GetExtension(x.Name),".nro"))){
      using(var stream=f.Open())Add(new Entry{kind=zip,group=P.GetFileName(z),file=f.Name,path=z+"  /  "+f.FullName,unit=z,hash=Digest(stream),size=f.Length,date=f.LastWriteTime.DateTime});
     }
    }
   }return;
  }
  foreach(bool off in new[]{false,true}){
   string dir=off?Park(r,i):i==0?r:Plugins(r);if(!Directory.Exists(dir))continue;
   if(i==1)Disk(dir,dir,off,false);
   else foreach(var d in Directory.GetDirectories(dir))if(!Link(d))Disk(Plugins(d),d,off,true);
  }
  if(i==1)ResourceRows();
 }
 string[] errors=new string[3];
 void RefreshAll(){
  string prior=selected==null?null:selected.file;
  UseWaitCursor=true;all.Clear();if(!Directory.Exists(roots[1]))Detect();
  for(int i=0;i<3;i++){
   errors[i]="";try{if(i<2)LoadLedger(i);Scan(i);}catch(Exception ex){errors[i]=ex.Message;}
  }
  foreach(var e in all.Where(x=>x.hash!=null)){
   var same=all.Where(x=>Eq(x.file,e.file)&&x!=e);
   if(e.kind!=zip&&!e.off&&same.Any(x=>x.kind==e.kind&&!x.off))e.issue="同名冲突";
   var others=same.Where(x=>x.kind!=zip&&x.kind!=e.kind&&!x.off).ToArray();
   if(e.kind==zip)e.other=String.Join("、",others.Where(x=>x.hash==e.hash).Select(x=>x.kind).Distinct());
   else if(others.Length>0)e.other=others.All(x=>x.hash==e.hash)?"相同":"不同";
   else e.other=errors[e.kind==pc?1:0]!=""||!Directory.Exists(roots[e.kind==pc?1:0])?"未读取":"未启用";
  }
  UseWaitCursor=false;Render();QueueCategoryPrompt();
  foreach(DataGridViewRow row in grid.Rows)if(((Entry)row.Tag).file==prior){grid.CurrentCell=row.Cells[0];break;}
 }

 void Render(){
  if(mode<0)return;
  string k=new[]{pc,sd,zip}[mode];var items=all.Where(x=>x.kind==k).ToList();
  location.Text=Directory.Exists(roots[mode])?roots[mode]:"未连接，请选择 "+(mode==1?"SD 卡根目录或游戏 Title ID 目录":mode==0?"Windows-MHGURecomp 或 mods 目录":"存放 Switch ZIP 的目录");
  string q=search.Text.Trim();int f=filter.SelectedIndex;
  grid.SuspendLayout();grid.Rows.Clear();
  grid.Columns[6].HeaderText=mode==2?"已启用端":"另一端";
  foreach(var e in items.OrderBy(x=>x.off).ThenBy(x=>x.group).ThenBy(x=>x.file)){
   if((f==1&&(e.off||mode==2))||(f==2&&!e.off)||(f==3&&e.other!="不同"&&e.issue==""))continue;
   if(String.Join(" ",e.file,e.version,e.source,e.group,e.hash,e.memo,e.cn,e.info).IndexOf(q,StringComparison.OrdinalIgnoreCase)<0)continue;
   int j=grid.Rows.Add(e.issue==""?e.State:e.issue,e.cn,e.info,e.file,e.version,e.source,e.other,e.group,e.size<0?"—":FormatSize(e.size),e.date.ToString("yyyy-MM-dd HH:mm"));
   var row=grid.Rows[j];row.Tag=e;
   row.Cells[0].Style.ForeColor=e.issue!=""?Color.Firebrick:e.off?Color.Gray:teal;
   if(e.other=="不同")row.Cells[6].Style.ForeColor=Color.DarkOrange;
  }
  grid.ResumeLayout();
  status.Text=errors[mode]!=""?"扫描不完整  "+errors[mode]:"显示 "+grid.Rows.Count+" / "+items.Count+" 项     "+(mode==2?"交付 ZIP 只读，按 NRO 摘要比对":("启用 "+items.Count(x=>!x.off)+"    停用 "+items.Count(x=>x.off)+"    需核对 "+items.Count(x=>x.issue!="")+"     启用仅表示文件在加载目录内"));
  Selection();
 }
 void Selection(){
  var e=selected;bool writable=e!=null&&mode!=2&&errors[mode]=="";
  undo.Enabled=mode>=0&&mode<2&&Directory.Exists(roots[mode]);
  uninstall.Enabled=writable&&!e.off&&(mode==0||e.bundle!=null);
  finish.Visible=mode==1&&e!=null&&e.issue=="部分停用"&&writable;
  inspect.Enabled=mode==1&&e!=null&&e.bundle!=null;toggle.Enabled=writable&&(mode!=1||e.bundle!=null);edit.Enabled=e!=null&&e.hash!=null;import.Enabled=mode>=0&&mode!=2&&Directory.Exists(roots[mode])&&errors[mode]=="";
  toggle.Text=mode==2?"只读":(e!=null&&e.off?"启用":"停用")+"整包";
  details.Text=e==null?"选择一行查看完整路径和来源。可搜索文件名、版本、来源、备注或摘要。":
   e.cn+"   "+e.info+Environment.NewLine+(e.bundle==null?"":"整包 "+e.group+"   "+e.bundle.files.Count+" 个文件   "+LabelFor(e.bundle)+Environment.NewLine)+e.State+"   "+e.path+Environment.NewLine+"来源   "+e.source+"     "+e.memo+Environment.NewLine+(e.hash==null?"纯资源目录，随整包切换":"SHA-256   "+e.hash)+"     "+(mode==0?"同目录整包启停":mode==1?"含对应资源，详见整包明细":"仅查看交付记录");
 }
 void Choose(){
  using(var d=new FolderBrowserDialog()){
   d.Description=new[]{"请选择重编端的 mods 或其上级目录","请选择 SD 卡根目录、0100770008DD8000 或原生 plugins 目录","请选择包含实机交付 ZIP 的目录"}[mode];
   d.ShowNewFolderButton=false;if(Directory.Exists(roots[mode]))d.SelectedPath=roots[mode];
   if(d.ShowDialog()!=DialogResult.OK)return;
   string r=d.SelectedPath;
   if(mode==0){
    if(!Eq(P.GetFileName(r),"mods"))r=P.Combine(r,"mods");
    if(!Directory.Exists(r))throw new Exception("找不到 mods 目录。");
   }else if(mode==1){
    if(r.EndsWith("\\"+nx,StringComparison.OrdinalIgnoreCase))r=r.Substring(0,r.Length-nx.Length-1);
    if(!Eq(P.GetFileName(r),title))r=Card(r);
    if(!Directory.Exists(Plugins(r)))throw new Exception("找不到 GU 1.4 的 nativeNX\\plugins 目录，请核对 SD 卡。");
   }
   roots[mode]=r;Save(config,roots);RefreshAll();
  }
 }
 bool Confirm(string msg){
  if(mode==0&&Process.GetProcessesByName("mhgurecomp").Length!=0)throw new Exception("请先退出重编版游戏。");
  return MessageBox.Show(this,msg+"\n\n请确认已退出游戏。切换共享依赖可能影响其他 Mod。","确认文件操作",MessageBoxButtons.OKCancel,MessageBoxIcon.Warning,MessageBoxDefaultButton.Button2)==DialogResult.OK;
 }
 void ValidateRoot(){
  var r=roots[mode];if(mode==2||!Directory.Exists(r)||!Eq(P.GetFileName(r),mode==0?"mods":title)||Link(r))throw new Exception("请重新选择有效目录。");
  string park=Park(r,mode);
  if(Directory.Exists(park)&&Link(park))throw new Exception("停用目录不能是链接。");
  if(mode==1&&(!Directory.Exists(Plugins(r))||Link(Plugins(r))||Link(P.Combine(r,"romfs"))||Link(P.Combine(r,@"romfs\nativeNX"))))throw new Exception("请核对插件目录。");
 }
 void Toggle(){
  CheckBusy();if(mode==1){PackageAction(false);return;}
  var e=selected;if(e==null)return;ValidateRoot();
  if(e.off)CheckActivation();
  CheckPC(e);var members=all.Where(x=>x.unit==e.unit).ToList();
  if(e.off&&members.Any(m=>all.Any(x=>x.kind==e.kind&&!x.off&&Eq(x.file,m.file))))throw new Exception("已存在同名启用项，请先处理冲突。");
  var dest=P.Combine(e.off?roots[0]:Park(roots[0],0),P.GetFileName(e.unit));
  string msg=(!e.off&&members.Any(x=>Eq(x.file,"mhgu-sdk.nro"))?"警告：停用共享 SDK 会使依赖它的 Mod 无法正常运行。\n\n":"")+toggle.Text+"    "+P.GetFileName(e.unit)+"\n"+"包含该目录所有资源及以下项目\n"+String.Join("\n",members.Select(x=>x.file))+"\n\n目标位置\n"+dest;
  if(!Confirm(msg))return;
  if(mode==0){
   string folder=Plugins(e.unit);
   int count=Directory.Exists(folder)?Directory.GetFiles(folder).Count(x=>Eq(P.GetExtension(x),".nro")):0;
   if(count!=members.Count(m=>m.hash!=null))throw new Exception("目录内容发生变化，请刷新后重试。");
  }
  if(Link(e.unit)||members.Any(m=>m.hash!=null&&Hash(m.path)!=m.hash))throw new Exception("检测到链接或文件已改变，请重新扫描。");
  Directory.CreateDirectory(P.GetDirectoryName(dest));
  Directory.Move(e.unit,dest);
  RefreshAll();
 }
 void Import(){
  using(var d=new OpenFileDialog{Filter="GU Mod|*.zip;*.rar;*.7z;*.nro"}){
   if(d.ShowDialog()==DialogResult.OK)Install(d.FileName);
  }
 }
 void DropMod(object sender,DragEventArgs e){
  var paths=e.Data.GetData(DataFormats.FileDrop) as string[];
  Run(()=>{Need(mode!=2,"交付 ZIP 页只读，请先选择安装平台。");Need(paths!=null&&paths.Length==1,"每次拖入一个文件或一个目录。");Install(paths[0]);});
 }
 void SaveNotes(){Save(meta,notes.Select(x=>x.Key+"\t"+String.Join("\t",x.Value)));}
 void Edit(){
  var e=selected;if(e==null||e.hash==null)return;
  using(var dlg=new Form{Text="本地标注 · "+e.file,ClientSize=new Size(550,350),Font=Font,StartPosition=FormStartPosition.CenterParent,FormBorderStyle=FormBorderStyle.FixedDialog,MaximizeBox=false,MinimizeBox=false}){
   var boxes=new TextBox[5];string[] a;notes.TryGetValue(e.hash,out a);
   for(int i=0;i<5;i++){
    dlg.Controls.Add(new Label{Text=new[]{"版本","来源","备注","中文名","功能"}[i],Left=18,Top=25+i*44,AutoSize=true});
    boxes[i]=new TextBox{Left=85,Top=22+i*44,Width=440,Text=a==null||i>=a.Length?"":a[i]};dlg.Controls.Add(boxes[i]);
   }
   dlg.Controls.Add(new Label{Left=18,Top=248,AutoSize=true,Text="按文件摘要跨端共用。留空恢复自动识别，* 表示本地标注。"});
   var ok=new Button{Text="保存",Left=415,Top=289,Width=110,Height=36,DialogResult=DialogResult.OK};dlg.Controls.Add(ok);dlg.AcceptButton=ok;
   if(dlg.ShowDialog(this)!=DialogResult.OK)return;
   notes[e.hash]=boxes.Select(b=>b.Text.Replace('\t',' ').Trim()).ToArray();SaveNotes();RefreshAll();
  }
 }
 void Run(Action a){try{a();}catch(Exception ex){UseWaitCursor=false;MessageBox.Show(this,ex.Message,"GU Mod 管理器",MessageBoxButtons.OK,MessageBoxIcon.Warning);}}
 Button Btn(Control parent,string name,int width,Action a,bool primary=false){
  var b=new Button{Text=name,Width=width,Height=34,FlatStyle=FlatStyle.Flat,BackColor=primary?teal:Color.White,ForeColor=primary?Color.White:navy,Margin=new Padding(3,5,3,3),Cursor=Cursors.Hand};
  b.FlatAppearance.BorderColor=primary?teal:Color.LightSteelBlue;b.Click+=(sender,args)=>Run(a);parent.Controls.Add(b);return b;
 }
 Manager(){
  Text="GU Mod 管理器 2.2.0   /   Switch + Recomp";StartPosition=FormStartPosition.CenterScreen;Font=new Font("Microsoft YaHei UI",10);
  BackColor=Color.FromArgb(243,246,249);ForeColor=navy;ClientSize=new Size(1280,740);MinimumSize=new Size(1080,590);
  var layout=new TableLayoutPanel{Dock=DockStyle.Fill,ColumnCount=1,RowCount=7};Controls.Add(layout);
  foreach(int n in new[]{62,48,32,0,36,129,55})layout.RowStyles.Add(new RowStyle(n==0?SizeType.Percent:SizeType.Absolute,n==0?100:n));
  layout.ColumnStyles.Add(new ColumnStyle(SizeType.Percent,100));
  layout.Controls.Add(new Label{Text="   GU    /    Mod 管理器                         拖到此处安装     /     ZIP · 7Z · RAR · 文件夹 · NRO",Font=new Font(Font.FontFamily,15,FontStyle.Bold),BackColor=navy,ForeColor=Color.White,Dock=DockStyle.Fill,Margin=Padding.Empty,TextAlign=ContentAlignment.MiddleLeft},0,0);
  var bar=new FlowLayoutPanel{Dock=DockStyle.Fill,Padding=new Padding(10,0,0,0),WrapContents=false};layout.Controls.Add(bar,0,1);
  view.Items.AddRange(new[]{"重编版 · Recomp","Switch · SD 卡","Switch · 交付 ZIP"});filter.Items.AddRange(new[]{"全部状态","已启用","已停用","差异与冲突"});
  foreach(var box in new[]{view,filter}){box.DropDownStyle=ComboBoxStyle.DropDownList;box.Width=box==view?180:130;box.Margin=new Padding(4,8,4,0);bar.Controls.Add(box);}
  bar.Controls.Add(new Label{Text="搜索",AutoSize=true,Margin=new Padding(14,11,2,0)});search.Width=155;search.Margin=new Padding(3,8,10,0);bar.Controls.Add(search);
  Btn(bar,"选择目录",104,Choose);Btn(bar,"刷新",80,RefreshAll);Btn(bar,"ID 检查",92,AuditIds);Btn(bar,"任务分类",96,()=>ShowCategories(false));
  Btn(bar,"打开目录",100,()=>{if(Directory.Exists(roots[mode]))Process.Start("explorer.exe","\""+roots[mode]+"\"");});
  location.Dock=status.Dock=DockStyle.Fill;location.Margin=status.Margin=new Padding(18,1,10,1);location.AutoEllipsis=true;status.TextAlign=ContentAlignment.MiddleLeft;
  layout.Controls.Add(location,0,2);layout.Controls.Add(status,0,4);
  grid.Dock=DockStyle.Fill;grid.Margin=new Padding(15,0,15,0);grid.BackgroundColor=Color.White;grid.BorderStyle=BorderStyle.None;
  grid.AllowUserToAddRows=grid.AllowUserToDeleteRows=grid.AllowUserToResizeRows=grid.RowHeadersVisible=grid.MultiSelect=grid.EnableHeadersVisualStyles=false;
  grid.SelectionMode=DataGridViewSelectionMode.FullRowSelect;grid.ReadOnly=true;grid.RowTemplate.Height=35;grid.ColumnHeadersHeight=39;
  grid.ColumnHeadersDefaultCellStyle.BackColor=Color.FromArgb(220,231,239);grid.ColumnHeadersDefaultCellStyle.ForeColor=navy;
  grid.DefaultCellStyle.SelectionBackColor=Color.FromArgb(197,234,230);grid.DefaultCellStyle.SelectionForeColor=navy;
  grid.AlternatingRowsDefaultCellStyle.BackColor=Color.FromArgb(246,249,251);grid.CellBorderStyle=DataGridViewCellBorderStyle.SingleHorizontal;grid.GridColor=BackColor;
  int j=0;foreach(string name in new[]{"状态","中文名称","功能说明","文件名","版本 / 构建","来源","另一端","所在包","大小","修改时间"}){
   int i=grid.Columns.Add("c"+j,name);grid.Columns[i].Width=new[]{88,182,318,235,150,260,92,195,92,160}[j++];
  }
  layout.Controls.Add(grid,0,3);details.Multiline=true;details.ReadOnly=true;details.WordWrap=false;details.ScrollBars=ScrollBars.Both;details.BackColor=Color.White;details.BorderStyle=BorderStyle.None;details.Dock=DockStyle.Fill;details.Margin=new Padding(16,0,16,0);layout.Controls.Add(details,0,5);
  var foot=new FlowLayoutPanel{Dock=DockStyle.Fill,Padding=new Padding(10,0,0,0)};layout.Controls.Add(foot,0,6);
  toggle=Btn(foot,"启停",99,Toggle,true);import=Btn(foot,"安装",76,Import);edit=Btn(foot,"编辑信息",98,Edit);inspect=Btn(foot,"整包明细",99,()=>PackageAction(true));
  uninstall=Btn(foot,"卸载",76,RemoveSelected);undo=Btn(foot,"回退上次",105,Undo);
  finish=Btn(foot,"补齐停用",108,()=>PackageAction(false,true));
  Btn(foot,"定位文件",110,()=>{if(selected!=null)Process.Start("explorer.exe","/select,\""+(mode==2?selected.unit:selected.path)+"\"");});
  Btn(foot,"复制详情",110,()=>{if(selected!=null)Clipboard.SetText(selected.file+"  "+selected.version+Environment.NewLine+details.Text);});
  filter.SelectedIndex=0;grid.SelectionChanged+=(s,e)=>Selection();filter.SelectedIndexChanged+=(s,e)=>Render();search.TextChanged+=(s,e)=>Render();
  view.SelectedIndexChanged+=(s,e)=>{filter.SelectedIndex=0;filter.Enabled=mode!=2;Render();if(Visible)QueueCategoryPrompt();};
  AllowDrop=true;
  DragEnter+=(s,e)=>e.Effect=mode<2&&e.Data.GetDataPresent(DataFormats.FileDrop)?DragDropEffects.Copy:DragDropEffects.None;
  DragDrop+=DropMod;
  view.SelectedIndex=0;Shown+=(s,e)=>Run(()=>{LoadSettings();RefreshAll();});
 }
 [STAThread] static void Main(){Application.EnableVisualStyles();Application.SetCompatibleTextRenderingDefault(false);using(var single=new System.Threading.Mutex(false,"Local\\GU-ModManager-1.2")){
   try{if(!single.WaitOne(0)){MessageBox.Show("管理器已打开。");return;}}catch(System.Threading.AbandonedMutexException){}
   try{Application.Run(new Manager());}finally{single.ReleaseMutex();}
  }}
}
