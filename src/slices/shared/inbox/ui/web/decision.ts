import { api, ApiError } from "#api";

type Status = { deliveryState: string; responseText?: string };
const delay = (signal:AbortSignal) => new Promise<void>((resolve,reject)=>{
  const abort=()=>{clearTimeout(timer);reject(signal.reason);};
  const timer=setTimeout(()=>{
    signal.removeEventListener("abort",abort);
    resolve();
  }, 8000);
  signal.addEventListener("abort", abort, {once:true});
  if (signal.aborted) abort();
});

/** Reopening a pending hire only reads the original letter. A blocked letter may be reconciled by the duty officer. */
export async function awaitDecision(
  recipient: string,
  requestId: string,
  signal: AbortSignal,
  submit: () => Promise<string>,
):Promise<string> {
  const path="/api/shared/inbox/"+encodeURIComponent(recipient)+"/letters/"+encodeURIComponent(requestId);
  let first=true;
  while (!signal.aborted) {
    let status:Status|undefined;
    try {
      status=await api<Status>(path,{signal});
    } catch(error){
      if (signal.aborted) throw error;
      if(error instanceof ApiError && error.status===404){
        if (!first) throw error;
        try {return await submit();}
        catch(reason) {if (signal.aborted) throw reason;}
      } else if (error instanceof ApiError && error.status < 500) throw error;
      else if(first) {await delay(signal);continue;}
    }
    if(status?.deliveryState==="completed")return status.responseText??"";
    if(status?.deliveryState==="abandoned") return "";
    first=false;
    await delay(signal);
  }
  throw signal.reason;
}
