function httpFailure(body,message){
  let data;
  try{data=JSON.parse(body)}catch{}
  const reason=data&&Object.hasOwn(data,'reason')&&typeof data.reason==='string'?data.reason:'';
  return [reason||'error',message,reason];
}
