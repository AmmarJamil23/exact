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
/*context{*/function contextPopover(e){
  const trigger=e.target.closest('[data-exact-context]');
  if(!trigger?.dataset.exactContext||!r.contains(trigger))return;
  const menu=popoverCommand(['showPopover',trigger.dataset.exactContext,trigger],trigger.dataset.k?.replace(/^n[0-9]+/,''));
  if(!menu)return;
  e.preventDefault();
  if(menu.contains(menu.getRootNode().activeElement))return;
  const items=menu.querySelectorAll('button,a[href],[tabindex="0"]');
  [...items].find(n=>!n.matches(':disabled')&&!n.closest('[aria-disabled=true]')&&
    !n.closest('[inert],dialog:modal')?.inert&&n.checkVisibility({visibilityProperty:true}))?.focus();
}
r.addEventListener('contextmenu',contextPopover);
/*}else{*//*}context*/
