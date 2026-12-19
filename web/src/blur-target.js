function blurActive(id){
  r._blurTabs?.(id);
  const node=r.getRootNode().activeElement;
  if(node!==r&&r.contains(node)&&(id===undefined||node.id===id))node.blur?.();
}
