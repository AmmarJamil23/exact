let activePointer;
function retirePointer(node){
  if(activePointer?.node!==node)return;
  const {id}=activePointer;
  activePointer=null;
  if(node.hasPointerCapture(id))node.releasePointerCapture(id);
}
function samplePointer(e){
  const {currentTarget:node,pointerId:id,type}=e,drag=activePointer;
  if(!e.isPrimary||node._retired)return;
  if(drag&&(drag.node!==node||drag.id!==id))return;
  const calls=node._pointer;
  if(!calls.paired)return calls[type](e);
  if(type==='pointerdown'){
    if(drag||e.button!==0)return;
    calls.suppress=null;
    node.setPointerCapture(id);
    activePointer={node,id,x:e.clientX,y:e.clientY};
  }else if(drag){
    if(Math.hypot(e.clientX-drag.x,e.clientY-drag.y)>4)calls.suppress=id;
    if(type==='pointerup')retirePointer(node);
  }else if(type==='pointerup')return;
  calls[type]?.(e);
}
function attachPointer(node,type,run){
  const calls=node._pointer??={};
  calls[type]=run;
  node.addEventListener(type,samplePointer);
  if(calls.paired||!calls.pointerdown||!calls.pointerup)return;
  calls.paired=true;
  node.addEventListener('pointermove',samplePointer);
  const cancel=e=>{
    if(activePointer?.node!==node||activePointer.id!==e.pointerId)return;
    calls.suppress=e.pointerId;
    retirePointer(node);
    calls.pointerup(e);
  };
  node.addEventListener('pointercancel',cancel);
  node.addEventListener('lostpointercapture',cancel);
  node.addEventListener('click',e=>{
    if(e.detail&&calls.suppress===e.pointerId){
      calls.suppress=null;
      e.preventDefault();
      e.stopImmediatePropagation();
    }
  },true);
}
