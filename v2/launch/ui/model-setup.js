import {fetchWithDeadline} from '../workspace/request.ts';
// The server allows 90 seconds for a model reply. Leave time for the final response.
const modelCheckTimeoutMs = 100_000;
const form=document.getElementById('model-setup');
const fields=form.elements, result=document.getElementById('model-result');
let provider,base,labels,refresh,request,stage;
function example(protocol=fields.protocol.value) {
  if (base==='local_model') return protocol==='openai'?'http://localhost:11434/v1':'http://localhost:8080';
  return protocol==='openai'?'https://openrouter.ai/api/v1':'https://openrouter.ai/api';
}
export function modelSetup(id,text,reload,providerId=id) {
  labels=text; refresh=reload;
  form.hidden=!id;
  if (id!==provider) {
    request?.abort();request=null;form.reset();provider=id;base=providerId;stage=null;
    if(id) fields.baseUrl.value=example();
  }
  if(!id)return;
  const fixed=base==='glm';
  document.getElementById('model-address-fields').hidden=fixed;
  for (const field of [fields.baseUrl,fields.model,fields.protocol]) field.disabled=fixed || Boolean(request);
  fields.key.required=base!=='local_model';
  fields.key.disabled=Boolean(request);
  document.getElementById('model-key-label').textContent=text[fixed?'glmKey':fields.key.required?'modelKey':'optionalKey'];
  document.getElementById('model-submit').disabled=Boolean(request);
  result.classList.toggle('busy',Boolean(request));
  result.textContent=labels[stage] || '';
}
fields.protocol.addEventListener('change',()=>{
  const current=fields.baseUrl.value;
  if (current===example('openai')||current===example('anthropic')) fields.baseUrl.value=example();
});
form.addEventListener('submit',async event=>{
  event.preventDefault();
  if(request || !provider)return;
  const id=provider, data=Object.fromEntries(new FormData(form));
  const active=new AbortController();request=active;stage='checking';modelSetup(id,labels,refresh,base);
  try{
    const r=await fetchWithDeadline('/api/model/'+id,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(data),signal:active.signal},modelCheckTimeoutMs);
    if (active.signal.aborted)return;
    if(r.ok){stage='saved';fields.key.value='';refresh();}
    else stage=({400:'settingsError',401:'keyError',403:'keyError',404:'missingModel',409:'loginBusy',429:'quotaError',500:'storage'})[r.status] || 'endpointError';
  }catch{if(!active.signal.aborted)stage='endpointError';}
  finally{if(request===active){request=null;modelSetup(id,labels,refresh,base);}}
});
