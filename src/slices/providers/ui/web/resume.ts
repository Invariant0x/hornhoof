import type { Ticket } from "./client";

// Only the opaque attempt reference survives a reload of this tab.
// Verification links, approval codes and API keys never go into storage.
export function saveAttempt(slot:string,ticket:Ticket){
 try{
   sessionStorage.setItem(slot,JSON.stringify({...ticket,expiresAt:Date.now()+600_000}));
   return true;
 }catch{return false}
}
export function takeAttempt(slot:string):Ticket|undefined{
 try{
  const raw=sessionStorage.getItem(slot);
  if(!raw)return;
  sessionStorage.removeItem(slot);
  const data=JSON.parse(raw);
  if(Number.isSafeInteger(data?.expiresAt)&&data.expiresAt>Date.now()&&
    typeof data.attempt==="string"&&/^[a-zA-Z0-9-]{16,64}$/.test(data.attempt)&&
    typeof data.expectedProfile==="string"&&/^(main|p[a-f0-9]{1,39})$/.test(data.expectedProfile))
    return {attempt:data.attempt,expectedProfile:data.expectedProfile};
 }catch{/* The server still expires abandoned attempts. */}
}
