let activePointer,endedPointer;
// A moved row can lose pending capture silently. Check before another
// control can stop the release, ignoring our own cancellation.
const pointerEnds=['pointerup','pointercancel'];
function endElsewhere(e){
  const {node,id}=activePointer;
  if(e.isTrusted&&id===e.pointerId&&!node.hasPointerCapture(id))
    node.dispatchEvent(new PointerEvent('pointercancel',e));
}
function retirePointer(node){
  if(activePointer?.node===node){
    for(const event of pointerEnds)removeEventListener(event,endElsewhere,true);
    endedPointer=activePointer;
    activePointer=null;
    const {id}=endedPointer;
    if(node.hasPointerCapture(id))node.releasePointerCapture(id);
  }
  if(node._retired&&endedPointer?.node===node)endedPointer.node=null;
}
function samplePointer(e){
  const {currentTarget:node,pointerId:id,type}=e,drag=activePointer;
  const cancel=type==='pointercancel'||type==='lostpointercapture';
  if(node._retired||(!cancel&&!e.isPrimary))return;
  if(drag&&(drag.node!==node||drag.id!==id))return;
  const calls=node._pointer;
  if(!calls.pointerdown||!calls.pointerup)return calls[type](e);
  const end=cancel||type==='pointerup';
  if(type==='pointerdown'){
    if(drag||e.button!==0)return;
    activePointer={node,id,x:e.clientX,y:e.clientY};
    for(const event of pointerEnds)addEventListener(event,endElsewhere,true);
  }else if(drag){
    if(cancel||Math.hypot(e.clientX-drag.x,e.clientY-drag.y)>4)drag.cancelled=true;
    if(end)retirePointer(node);
  }else if(end)return;
  calls[end?'pointerup':type]?.(e);
  if(type==='pointerdown'&&activePointer?.node===node)node.setPointerCapture(id);
}
function attachPointer(node,type,run){
  const calls=node._pointer??={};
  calls[type]=run;
  node.addEventListener(type,samplePointer);
  if(type==='pointermove'||!calls.pointerdown||!calls.pointerup)return;
  for(const event of ['pointermove','pointercancel','lostpointercapture'])
    node.addEventListener(event,samplePointer);
}
// A touch click can land on the row now under the finger.
function checkPointerClick(e){
  if(!endedPointer||endedPointer.id!==e.pointerId)return;
  const {node,cancelled}=endedPointer;
  endedPointer=null;
  if(e.type==='pointerdown'||!e.detail||(!cancelled&&node?.contains(e.target)))return;
  e.preventDefault();
  e.stopImmediatePropagation();
}
r.addEventListener('pointerdown',checkPointerClick,true);
r.addEventListener('click',checkPointerClick,true);
