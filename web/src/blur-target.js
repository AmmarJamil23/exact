function blurActive(id){
  if(r._tabFocus&&(id===undefined||r._tabFocus.id===id))r._tabFocus=null;
  const node=r.getRootNode().activeElement;
  if(node!==r&&r.contains(node)&&(id===undefined||node.id===id))node.blur?.();
}
