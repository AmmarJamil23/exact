function openFilePicker(input) {
  if (input.matches(':disabled')) return;
  if (input.files.length) input.files = new DataTransfer().files;
  input.addEventListener('click', e => e.stopImmediatePropagation(), {capture:true, once:true});
  input.click();
}
let pickerHost;
const fileChange = handler => function (event) {
  event.stopPropagation();
  const input = event.target, files = input.files, key = input._k ?? input.dataset.k;
  const deliver = app => {
    pickerHost = app;
    if (!input.isConnected || !r.contains(input) || (input._k ?? input.dataset.k) !== key) return;
    return handler.call(this, {target: input, picked: app.pickFiles(files), stopPropagation() {}});
  };
  return pickerHost ? deliver(pickerHost) : $modReady.then(host => host.dataSources()).then(deliver);
};
