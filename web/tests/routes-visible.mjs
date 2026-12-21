// The scene supplies text and controls; a plain multi-page document supplies browser history
// and focus. checkVisibility includes opacity and CSS visibility, but cannot detect occlusion,
// clipping, text colours matching the background, or text outside the viewport.
import {siteFor} from './routes-browser.mjs';
import {compareFrame} from './comparison.mjs';
import {fixtureReady} from './support/browser.mjs';
export const painted=`[...new Set([...document.body.querySelectorAll('*')].filter(n=>!['SCRIPT','STYLE'].includes(n.tagName)&&n.checkVisibility({checkOpacity:true,checkVisibilityCSS:true,contentVisibilityAuto:true})).flatMap(n=>[...n.childNodes].filter(c=>c.nodeType===3).map(c=>c.textContent).filter(Boolean)))].sort()`;
const escape=s=>String(s).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('"','&quot;');
const body=f=>f.plain.map(n=>n.press?`<button data-testid="${escape(n.id)}">${escape(n.text)}</button>`:n.input?`<input data-testid="${escape(n.id)}">`:`<div data-testid="${escape(n.id)}">${escape(n.text)}</div>`).join('')+
  (f.list?'<div id="arrival-pane" tabindex="-1"></div>':'');
const plain=f=>'<!doctype html><title>reference</title><body>'+body(f);
const focus=page=>page.evaluate(`document.activeElement?.dataset.testid||document.activeElement?.tagName`);
const target=id=>'[data-testid="'+id+'"]';
const focusAt=(page,selector)=>page.evaluate(`{const node=document.querySelector(${JSON.stringify(selector)});if(node){if(node.tabIndex<0)node.tabIndex=-1;node.focus({preventScroll:true});}}`);
const contains=(frame,id)=>frame.plain.some(n=>n.id===id);
const pane=frame=>contains(frame,'not-found')?target('not-found'):frame.url==='/'&&contains(frame,'list')?target('list'):'#arrival-pane';
const control=(step,frame)=>step.op==='press'?step.id:
  step.url?(frame.list&&['open','push'].includes(step.op)?null:step.op==='replace'?'replaceTo':step.op):
  ['increment','save','refresh','next','replace','refused'].includes(step.op)?step.op:null;
async function arrive(page,frame,pressed,changedVisit) {
  if(contains(frame,pressed))await focusAt(page,target(pressed));
  else if(frame.list&&changedVisit)await focusAt(page,pane(frame));
}
async function traverse(page,entry) {
  await page.call('Page.navigateToHistoryEntry',{entryId:entry.id});
  await fixtureReady({async evaluate() {
    if(!await page.evaluate(`location.href===${JSON.stringify(entry.url)}&&document.readyState==='complete'`))return false;
    const history=await page.call('Page.getNavigationHistory');
    return history.entries[history.currentIndex].id===entry.id;
  }},'browser history traversal');
}
export async function reference(tab,run){let frame;const page=await tab({cache:true});try{return await siteFor((_,res)=>{res.setHeader('Content-Type','text/html');res.end(plain(frame));},origin=>run({page,origin,set:f=>frame=f}));}finally{await page.close();}}
// Record every dimension at every checkpoint, including when another dimension already differs.
export async function observe(page,ref,p,i,errors,press){
  const want=p.expected[i],previous=p.expected[i-1],step=p.steps[i-1];ref.set(want);
  if(!i)await ref.page.navigate(ref.origin+want.url);
  else {
    const h=await ref.page.call('Page.getNavigationHistory'),delta=want.historyPosition-previous.historyPosition;
    if(step.op==='reload')await ref.page.reload();
    else if(['back','forward'].includes(step.op)){
      if(delta)await traverse(ref.page,h.entries[h.currentIndex+delta]);
    } else {
      const id=control(step,want);
      if(contains(previous,id))await press(ref.page,target(id));
      const active=await focus(ref.page),arrival=want.visit!==previous.visit;
      const contracted=['go','open'].includes(step.op)&&want.visits.length<previous.visits.length;
      if(delta<0)await traverse(ref.page,h.entries[h.currentIndex+delta]);
      else if(delta) {
        // The browser keeps Back's opener. The authored shared controls also survive arrival.
        await ref.page.navigate(ref.origin+want.url,true);
        await arrive(ref.page,want,active,arrival);
      } else {
        if(want.url!==previous.url)await ref.page.evaluate(`history.replaceState(null,'',${JSON.stringify(want.url)})`);
        await ref.page.evaluate(`document.body.innerHTML=${JSON.stringify(body(want))}`);
        if(!contracted) {
          if(active==='DIV'&&want.list&&!arrival)await focusAt(ref.page,pane(want));
          else await arrive(ref.page,want,active,arrival);
        }
      }
    }
  }
  await ref.page.evaluate(`navigation.updateCurrentEntry({state:{visit:${want.visit}}})`);
  const checks={painted:[await page.evaluate(painted),want.painted]};
  const h=await page.call('Page.getNavigationHistory'),rh=await ref.page.call('Page.getNavigationHistory');
  checks.history=[{length:h.entries.length,index:h.currentIndex,url:new URL(h.entries[h.currentIndex].url).pathname+new URL(h.entries[h.currentIndex].url).search},{length:rh.entries.length,index:rh.currentIndex,url:new URL(rh.entries[rh.currentIndex].url).pathname+new URL(rh.entries[rh.currentIndex].url).search}];
  checks.focus=[await focus(page),await focus(ref.page)];
  for(const [kind,[actual,expected]]of Object.entries(checks))try{compareFrame(actual,expected,`${p.name} checkpoint ${i} ${kind}`,kind);}catch(error){errors.push({step:i,kind,actual,expected});}
}
// Independent load/reload/deep-link legs, generated from every published route and the missing URL.
export async function lifecycle(page,origin,ref,entries,errors,home,press){
  const facts=async p=>{const h=await p.call('Page.getNavigationHistory');return {length:h.entries.length,index:h.currentIndex,url:new URL(h.entries[h.currentIndex].url).pathname+new URL(h.entries[h.currentIndex].url).search,focus:await focus(p)}};
  const check=async label=>{const a=await facts(page),b=await facts(ref.page);for(const kind of Object.keys(a))if(a[kind]!==b[kind])errors.push({label,kind,actual:a[kind],expected:b[kind]});};
  async function roundTrip(label){
    await page.reload();await ref.page.reload();await check(label+' reload');
    for(const delta of [-1,1]){
      for(const p of [page,ref.page]){
        const h=await p.call('Page.getNavigationHistory');
        await traverse(p,h.entries[h.currentIndex+delta]);
      }
      await check(label+(delta<0?' Back':' Forward'));
    }
  }
  for(const entry of entries){
    const f=entry.frame;if(!f?.plain)continue;ref.set(f);
    await page.navigate(origin+'/__outside');await ref.page.navigate(ref.origin+'/__outside');
    await page.navigate(origin+entry.url);await ref.page.navigate(ref.origin+f.url);await check(entry.url+' cold');
    await roundTrip(entry.url);
  }
  // A trusted press, reload, Back and Forward keep the native entry and departure control.
  const row=home?.plain.find(n=>n.press&&n.id.startsWith('row-')),destination=entries.find(e=>e.url===(row?'/notes/'+row.id.slice(4):'/items/a'));
  if(home&&destination){
    await page.call('Page.addScriptToEvaluateOnNewDocument',{source:`self.fetch=async url=>new Response(JSON.stringify(String(url).endsWith('/notes')?[{id:1,title:'One'},{id:2,title:'Two'}]:{id:1,title:'One'}))`});
    ref.set(home);await page.navigate(origin+'/');await ref.page.navigate(ref.origin+'/');
    const id=row?.id??'push';
    await fixtureReady(page,'home press',`!!document.querySelector(${JSON.stringify(target(id))})`);
    if(!row)await page.evaluate(`(()=>{const n=document.querySelector('[data-testid=destination]');n.value='/items/a';n.dispatchEvent(new InputEvent('input',{bubbles:true}));})()`);
    await press(ref.page,target(id));const active=await focus(ref.page);
    await press(page,target(id));ref.set(destination.frame);await ref.page.navigate(ref.origin+destination.url);
    await arrive(ref.page,destination.frame,active,true);await check('press');
    await roundTrip('press');
  }

}
