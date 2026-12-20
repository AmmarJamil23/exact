let activePointer,endedPointer;
function retirePointer(node){
  if(activePointer?.node===node){
    endedPointer=activePointer;
    activePointer=null;
    const {id,watch}=endedPointer;
    watch.abort();
    if(node.hasPointerCapture(id))node.releasePointerCapture(id);
  }
  if(node._retired&&endedPointer?.node===node)endedPointer.node=null;
}
// A row moved before its first sample can lose capture without a lostpointercapture event.
function displacedPointer(e){
  const {node,id}=activePointer;
  if(e.pointerId===id&&!e.composedPath().includes(node))
    node.dispatchEvent(new PointerEvent('pointercancel',e));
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
    const watch=new AbortController();
    activePointer={node,id,x:e.clientX,y:e.clientY,watch};
    for(const event of ['pointerup','pointercancel'])
      node.getRootNode().addEventListener(event,displacedPointer,{capture:true,signal:watch.signal});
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
r.addEventListener('pointerdown',()=>endedPointer=null,true);
r.addEventListener('click',e=>{
  if(!e.detail||!endedPointer||endedPointer.id!==e.pointerId)return;
  const {node,cancelled}=endedPointer;
  endedPointer=null;
  if(!cancelled&&node?.contains(e.target))return;
  e.preventDefault();
  e.stopImmediatePropagation();
},true);
