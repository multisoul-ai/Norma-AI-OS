function createSidebar(root) {
  const english = new URLSearchParams(location.search).get('lang') === 'en';
  const l = (cn,en) => english ? en : cn;
  const b = {
    live:l('进行中','In progress'),done:l('已完成','Completed'),cancel:l('已取消','Canceled'),
    review:l('待验收','In review'),closed:l('已关闭','Closed'),
    me:l('你','You'),home:l('总览','Overview'),decisions:l('决策记录','Decisions'),
    files:l('文件','Files'),all:l('全部项目','All projects'),comment:l('添加评论…','Add a comment…'),
    search:l('搜索事项','Search items'),staff:l('Norma 幕僚','Norma · Chief of Staff'),
    project:l('项目','Projects'),auto:l('自动化','Automations'),send:l('发送','Send'),
    now:l('刚刚','Now'),unread:l('未读','Unread')
  };
  Object.assign(I, {
    home:'<path d="M3.5 10 12 3l8.5 7v10h-6v-6h-5v6h-6z"/>',
    pane:'<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M15 4v16"/>',
    filter:'<path d="M3 6h18M6 12h12m-9 6h6"/>',
    moon:'<path d="M21 14A9 9 0 0 1 10 3a9 9 0 1 0 11 11Z"/>',
    arrow:'<path d="M20 12H4m7-7-7 7 7 7"/>',
    folder:'<path d="M3 6a1 1 0 0 1 1-1h5l2 2h9a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1Z"/>',
    right:'<path d="M9 6l6 6-6 6"/>'
  });
  const projects = [...new Set(tasks.map(t=>t.project))];
  const rows = [
    [39,0,'调整幕僚模式的三栏布局','live','2 分钟','保留任务导航和对话，把进度、执行记录与文件放在右栏。'],
    [38,0,'采集画布缩放时的帧耗时','live','18 分钟','在连续缩放时采集帧耗时，核对纹理上传次数。'],
    [37,1,'验收官网移动端下载页','review','36 分钟','已在三种手机宽度下检查下载按钮和版本说明，等待验收。'],
    [36,0,'修复多项目切换后终端焦点丢失','done','2 小时','切回项目时，键盘焦点会回到上次使用的终端。'],
    [35,0,'合并重复的会话恢复提示','cancel','昨天','已包含在会话恢复改造中，取消重复任务。'],
    [34,0,'检查语音输入的首字延迟','done','昨天','已将麦克风预热移到后台，完成中英文输入回归。'],
    [33,1,'更新 macOS 安装说明','done','2 天','已补充首次打开应用时的操作说明。'],
    [32,0,'补充工作空间快捷键','done','2 天','快捷键设置支持录制和恢复默认值。'],
    [31,0,'验证浅色主题的菜单对比度','done','3 天','浅色主题下的悬停背景已调整，键盘焦点清晰可见。'],
    [30,1,'整理版本更新记录','done','3 天','下载页已添加版本记录入口。'],
    [29,0,'清理过期的构建缓存','done','4 天','保留最近一次成功构建的缓存。']
  ];
  const items = rows.map(([id,p,title,status,age,note])=>({
    id,p,title,status,age,note,unread:[39,37,36].includes(id),draft:'',log:[],expanded:false
  }));
  const source = tasks.find(t=>t.id==='t1');
  const narrow=matchMedia('(max-width: 1180px)');
  let visible=!narrow.matches, page='home', selected, file, run, more=false, search=false, query='', project=-1, unread=false;
  let listTop=0, detailTop=0, automation=true;
  const get = selector => root.querySelector(selector);
  const closed = t => ['done','cancel'].includes(t.status);
  const mark = orb();
  const when = t => t.age==='now'? b.now : !english?t.age:t.age.replace('昨天','Yesterday').replace(' 分钟','m').replace(' 小时','h').replace(' 天','d');
  const button = (key,label,action,attributes='') => `<button class="icon-button" data-do="${action}" title="${label}" aria-label="${label}" ${attributes}>${ico(key)}</button>`;
  function status(key){
    const shapes = {
      live:'<path fill="currentColor" stroke="none" d="M12 6a6 6 0 0 1 0 12Z"/>',
      review:'<circle cx="12" cy="12" r="4" fill="currentColor"/>',
      done:'<path d="m8 12 3 3 5-6"/>',cancel:'<path d="m6 18 12-12"/>',
    };
    const label=b[key];
    return `<svg role="img" aria-label="${label}" class="state s-${key}" viewBox="0 0 24 24"><title>${label}</title><circle cx="12" cy="12" r="9"/>${shapes[key]}</svg>`;
  }
  function commentBox(){
    return `<form class="comment-box">
      <textarea rows="1" placeholder="${b.comment}" aria-label="${b.comment}">${esc(selected.draft)}</textarea>
      <span>⌘ ↵</span><button type="submit" aria-label="${b.send}" ${selected.draft.trim()?'':'disabled'}>${ico('up')}</button>
    </form>`;
  }
  function list(){
    const matching=items.filter(t=>(project<0||t.p===project)&&(!unread||t.unread)&&
      ('#'+t.id+' '+t.title+' '+projects[t.p]).toLowerCase().includes(query.toLowerCase().trim()));
    function group(done){
      const groupItems=matching.filter(t=>closed(t)===done);
      const limit=done&&!more&&!query?4:groupItems.length;
      if(!groupItems.length)return '';
      return `<section id="${done?'closed':'active'}" class="group">
        <h3>${done?b.closed:b.live}<small>${groupItems.length}</small></h3>
        ${groupItems.slice(0,limit).map(t=>`<button class="item" data-item="${t.id}" title="${t.title}">
          ${status(t.status)}<span class="number">#${t.id}</span><span class="summary">${t.title}</span>
          ${t.status==='review'?'<span class="review-label">'+b.review+'</span>':''}
          ${t.unread?`<i class="new-dot" aria-label="${b.unread}"></i>`:''}<time>${when(t)}</time></button>`).join('')}
        ${done&&groupItems.length>4&&!query?`<button class="show-more" data-do="more" aria-expanded="${more}">${more?l('收起','Show less'):l('再显示 '+(groupItems.length-4)+' 项','Show '+(groupItems.length-4)+' more')}${ico('chev')}</button>`:''}
      </section>`;
    }
    const filters=project!==-1||unread;
    return `<div class="profile">${mark}<div><strong>${b.staff}</strong><div class="muted">Norma OS · ${items.filter(t=>t.unread).length} ${l('条未读','unread')}</div></div>
      <div class="grow"></div>${button('search',b.search,'search','aria-expanded="'+search+'"')}
      ${button('filter',l('筛选事项','Filter items'),'filter','aria-expanded="false" aria-pressed="'+filters+'"')}
      <div class="filters-pop" hidden>${[[-1,b.all],...projects.map((p,i)=>[i,p])].map(([id,p])=>`<button data-project="${id}" aria-pressed="${project===id}">${p}${project===id?ico('check'):''}</button>`).join('')}
        <button data-do="unread" aria-pressed="${unread}">${l('只看未读','Unread only')}${unread?ico('check'):''}</button></div>
      </div>
      ${search?`<div class="find">${ico('search')}<input aria-label="${b.search}" type="search" placeholder="${b.search}" value="${esc(query)}">${button('close',l('关闭搜索','Close search'),'search')}</div>`:''}
      ${filters?`<button data-do="reset" class="reset">${[projects[project],unread?b.unread:''].filter(Boolean).join(' · ')}${ico('close')}</button>`:''}
      <div class="stream">${matching.length?group(false)+group(true):`<p class="no-items">${l('没有匹配的事项','No items found')}</p>`}
      ${search?'':`<section class="group projects"><h3>${b.project}</h3>
        ${projects.map((p,i)=>`<button data-project="${i}" aria-pressed="${project===i}"><span class="project-badge">${i?'W':'N'}</span>${p}<span class="grow"></span><time>${items.filter(t=>t.p===i&&!closed(t)).length} ${l('项进行中','active')}</time></button>`).join('')}
      </section>
      <section class="group automation"><h3>${b.auto}</h3>
        <button data-do="automation" role="switch" aria-checked="${automation}">${ico('moon')}${l('整理记忆','Organize memory')}<span class="grow"></span><time>${automation?l('每天 22:00','Daily 22:00'):l('已暂停','Paused')}</time><i></i></button>
      </section>`}</div>`;
  }
  function attachment(i){
    return `<button class="attachment" data-file="${i}">${ico('file')}${source.files[i].path.split('/').pop()}</button>`;
  }
  function detail(){
    const t=selected;
    const workers = t.id===39 ? source.workers : [];
    const runs=workers.map(w=>[w.agent,w.engine,w.state==='Active'?'live':w.state==='Reclaimed'?'done':'cancel',w.role,w.note]);
    const note=(author,time,text,extra='')=>`<article class="entry">
      <header>${author===b.me?'<span class="avatar">A</span>':mark}${author}<time>${time}</time></header>
      <div>${esc(text)}</div>${extra}</article>`;
    const event=(text,time)=>`<div class="event"><i></i><span>${esc(text)}</span><time>${time}</time></div>`;
    return `<header class="detail-head">
      <h2 tabindex="-1"><span class="number">#${t.id}</span> ${t.title}</h2>
      <div class="metadata"><label>${status(t.status)}<select aria-label="${l('事项状态','Item status')}">
      ${['live','review','done','cancel'].map(key=>`<option value="${key}" ${t.status===key?'selected':''}>${b[key]}</option>`).join('')}</select>${ico('chev')}</label>
      ${projects[t.p]}<time>${when(t)}</time></div>
      ${runs.length?`<div class="runs">${runs.map(([name,engine,state,title],i)=>`
        <button data-run="${i}" aria-expanded="${run===i}" aria-describedby="run-${i}">${status(state)}<span>${name}</span>
        <span role="tooltip" id="run-${i}">${title}<small>${name} · ${engine} · ${b[state]}</small></span></button>`).join('')}</div>`:''}
      ${runs[run]?`<div class="run-info"><strong>${runs[run][0]} · ${runs[run][1]}</strong>　${runs[run][3]} · ${runs[run][4]}</div>`:''}</header>
      <div class="stream timeline"><div class="timeline-log">
        ${t.id===39?
          note(b.staff,'14:25',t.note)+
          event('Grace 开始调研任务分组','14:26')+
          note(b.staff,'14:30','Grace 已完成调研。任务按状态分组，同一任务的执行记录集中展示。',`
            <details ${t.expanded?'open':''}><summary>${l('展开完整方案','Show full plan')}</summary>左栏切换任务，中栏继续对话，右栏查看进度与文件。查看其他事项时保留当前对话草稿。</details>
            <div class="attachments">${attachment(0)+attachment(1)}</div>`)+
          event('Kevin 和 Iris 开始调整原型与文档','14:32')+
          note(b.staff,'14:34','三栏布局已完成。Kevin 在调整分组，Iris 在核对任务与 Worker 的对应关系。'):
          note(b.staff,when(t),t.note)}
        ${t.log.map(m=>m.text?note(b.me,b.now,m.text):event(l('你将状态改为','You changed the status to ')+b[m.status],b.now)).join('')}
      </div></div><div class="reply">${commentBox()}</div>`;
  }
  function section(){
    if(file!==undefined){
      const path=source.files[file].path;
      return `<div class="stream reading"><h2>${esc(path.split('/').pop())}</h2>${renderFile(path)}</div>`;
    }
    if(selected)return detail();
    if(page==='home')return list();
    const link=(t,title)=>`<button class="related" data-item="${t.id}">${status(t.status)}<span>${title}<small>#${t.id} · ${t.title}</small></span>${ico('right')}</button>`;
    return `<div class="stream reading"><h2>${b.decisions}</h2>
      ${link(items[0],'保留左侧任务分组，打开详情时只切换右栏。')}
      ${link(items[4],'将重复提示合并到会话恢复任务。')}</div>`;
  }
  function paint(){
    const pane=get('#overview');
    const showFiles=page==='files';
    root.classList.toggle('sidebar-open',visible);
    get('[data-do="toggle"]').setAttribute('aria-expanded',visible);
    get('.task-files').hidden=!showFiles;
    pane.classList.toggle('files-open',showFiles);
    const tabs=['home','decisions','files'].map(key=>`<button data-page="${key}" aria-current="${page===key}">${ico(key==='files'?'folder':key==='decisions'?'clock':key)}${b[key]}</button>`).join('');
    pane.innerHTML=`<nav>${selected?`<button data-do="back">${ico('arrow')}${file!==undefined?'#'+selected.id:b[page]}</button>`:tabs}
      </nav>${showFiles?'':section()}`;
    if(!showFiles)get('#overview .stream').scrollTop=file!==undefined?0:selected?detailTop:listTop;
  }
  function remember(){
    const stream=get('#overview .stream');
    if(!visible||!stream||file!==undefined)return;
    if(selected)selected.expanded=!!get('#overview details[open]');
    if(selected) detailTop=stream.scrollTop;
    else listTop=stream.scrollTop;
  }
  function back(){
    let focus;
    if(file!==undefined){focus='[data-file="'+file+'"]'; file=undefined;}
    else if(selected){focus='[data-item="'+selected.id+'"]';selected=undefined;run=undefined;}
    else if(page==='home'&&search){query='';search=false;focus='[data-do="search"]';}
    else {visible=false;}
    paint();
    const destination=visible?(get('#overview '+focus)||get('#overview nav button')):get('[data-do="toggle"]');
    destination.focus({preventScroll:true});
  }
  function updateItem(change){
    selected.log.push(change);
    selected.age='now';
    if(change.status)selected.status=change.status;
    remember();
    paint();
    const stream=get('#overview .stream');
    stream.scrollTop=stream.scrollHeight;
    get(change.status?'#overview select':'#overview textarea').focus();
  }
  function filterMenu(open){
    const menu=get('.filters-pop');
    if(!menu)return;
    menu.hidden=!open;
    get('[data-do="filter"]').setAttribute('aria-expanded',open);
    if(open)menu.querySelector('button[aria-pressed=true]').focus();
  }
  root.addEventListener('click',event=>{
    const btn=event.target.closest('button');
    if(!event.target.closest('.profile'))filterMenu(false);
    if(!btn||btn.form||!btn.matches('[data-do="toggle"],#overview button'))return;
    remember();
    const d=btn.dataset, action=d.do;
    let focus;
    if(action==='back')return back();
    if(action==='filter')return filterMenu(get('.filters-pop').hidden);
    if(action==='toggle'){visible=!visible;focus=visible?'nav button':null;}
    if(d.page){page=d.page;listTop=0;focus='[data-page="'+page+'"]';}
    if(d.item){
      selected=items.find(t=>t.id===+d.item);
      selected.unread=false;detailTop=0;visible=true;run=undefined;focus='h2';
    }
    if(d.file!==undefined){
      file=+d.file;visible=true;focus='[data-do="back"]';
    }
    if(d.run!==undefined){run=run===+d.run?undefined:+d.run;focus='[data-run="'+d.run+'"]';}
    if(action==='search'){search=!search;query='';focus=search?'input':'[data-do="search"]';listTop=0;}
    if(action==='more'){more=!more;focus='[data-do="more"]';}
    if(action==='automation'){automation=!automation;focus='[data-do="automation"]';}
    if(d.project!==undefined||action==='reset'||action==='unread'){
      if(action==='unread')unread=!unread;
      else if(action==='reset'){project=-1;unread=false;}
      else project=+d.project===project?-1:+d.project;
      focus='[data-do="filter"]';listTop=0;
    }
    paint();
    if(!visible)get('[data-do="toggle"]').focus();
    else if(focus)get('#overview '+focus)?.focus({preventScroll:true});
  });
  root.addEventListener('change',event=>{
    if(event.target.matches('#overview select'))updateItem({status:event.target.value});
  });
  root.addEventListener('input',event=>{
    const el=event.target;
    if(!el.closest('#overview'))return;
    if(el.type==='search'){
      query=el.value;
      const template=document.createElement('template');
      template.innerHTML=list();
      get('#overview .stream').replaceWith(template.content.querySelector('.stream'));
    }
    if(!el.matches('textarea'))return;
    selected.draft=el.value;
    el.form.querySelector('button').disabled=!el.value.trim();
  });
  root.addEventListener('submit',event=>{
    if(!event.target.matches('.comment-box'))return;
    event.preventDefault();
    const text=selected.draft.trim();
    if(!text)return;
    selected.draft='';
    updateItem({text});
  });
  root.addEventListener('keydown',event=>{
    const el=event.target;
    if(event.isComposing||!el.closest('#overview'))return;
    if(event.key==='Enter'&&el.matches('textarea')&&(event.metaKey||event.ctrlKey)){
      event.preventDefault();el.form.requestSubmit();
    }
    if(el.closest('.filters-pop')&&['ArrowDown','ArrowUp'].includes(event.key)){
      event.preventDefault();
      const options=[...get('.filters-pop').children];
      options[(options.indexOf(el)+(event.key==='ArrowDown'?1:-1)+options.length)%options.length].focus();
    }
    if(event.key!=='Escape'||!visible)return;
    event.stopPropagation();
    if(run!==undefined&&file===undefined){
      event.preventDefault();
      get('[data-run="'+run+'"]').click();
      return;
    }
    if(get('.filters-pop:not([hidden])')){filterMenu(false);get('[data-do="filter"]').focus();return;}
    if(!el.matches('select')){event.preventDefault();back();}
  });
  root.addEventListener('focusout',event=>{
    if(event.target.closest('.filters-pop')&&!event.relatedTarget?.closest('.filters-pop,[data-do="filter"]'))filterMenu(false);
  });
  narrow.addEventListener('change',()=>{remember();visible=!narrow.matches;paint();});
  return {paint,remember,toggleLabel:l('切换右侧栏','Toggle sidebar'),title:l('事项与文件','Items and files')};
}
