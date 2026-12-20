function popoverCommand([method,id,source],key){
  const anchor=typeof source==='string'?focusById(source,key,node=>node):source;
  return focusById(id,key,node=>{
    if(node.popover==null)return;
    const open=node.matches(':popover-open');
    if(method==='hidePopover'||open&&method==='togglePopover'){
      if(open)node.hidePopover();
    }else if(!open)node.showPopover(anchor?{source:anchor}:undefined);
    else if(node.ownerDocument.activeElement===node.ownerDocument.body){
      node.querySelector('[autofocus]:not(:disabled)')?.focus({preventScroll:true});
    }
    return node;
  });
}
/*context{*/function contextPopover(e,trigger=e.target.closest('[data-exact-context]')){
  if(!trigger?.dataset.exactContext||!r.contains(trigger))return;
  const {exactContext:id,k}=trigger.dataset;
  const key=k?.replace(/^n[0-9]+/,'');
  // A release outside an auto popover can dismiss it before its first paint.
  if(e.buttons===2&&e.type==='contextmenu'){
    if(!focusById(id,key,n=>n.popover!=null))return;
    e.preventDefault();
    const press=new AbortController();
    const finish=end=>{
      press.abort();
      // A handler can move the invoker. Only pointerup preserves subpixel coordinates.
      const still=Math.abs(end.clientX-e.clientX)<1&&Math.abs(end.clientY-e.clientY)<1;
      if(end.type==='pointerup'&&end.button===2&&(still||end.composedPath().includes(trigger))&&
        trigger.dataset.exactContext===id&&trigger.dataset.k===k)contextPopover(end,trigger);
    };
    for(const type of ['pointerup','pointercancel','pointerdown','keydown'])
      window.addEventListener(type,finish,{capture:true,signal:press.signal});
    return;
  }
  const menu=popoverCommand(['showPopover',id,trigger],key);
  if(!menu)return;
  if(e.type==='contextmenu')e.preventDefault();
  if(!menu.contains(menu.getRootNode().activeElement))
    menu.querySelector('button:enabled:not([aria-disabled=true]),a[href],[tabindex="0"]')?.focus();
}
r.addEventListener('contextmenu',contextPopover);
/*}else{*//*}context*/
