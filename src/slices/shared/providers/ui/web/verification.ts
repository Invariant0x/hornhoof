const OFFICIAL_VERIFICATION_URL = "https://auth.openai.com/codex/device";

export function isVerificationUrl(url: string): boolean {
  return url === OFFICIAL_VERIFICATION_URL;
}

// The pinned client issues an opaque challenge, not arbitrary OAuth parameters:
// 44 characters from `setup-token`, 45 from `auth login`.
export function isClaudeUrl(value: unknown): value is string {
  return (
    typeof value === "string" && /^https:\/\/claude\.ai\/oauth\/authorize\?[a-zA-Z0-9_-]{44,45}$/.test(value)
  );
}

function trusted(value:unknown) {
 if (typeof value!=="string"||value.length>8192||!value.startsWith("https://")||/[\s\\]/.test(value))return;
 try {
  const url=new URL(value);
  if(url.username||url.password||url.hash||url.port||/[@:]/.test(value.slice(8).split(/[/?#]/)[0]!))return;
  return url;
 }catch{return}
}
export function isKimiUrl(value:unknown){
 const url=trusted(value);
 return !!url&&/^(?:[a-z\d-]+\.)*kimi\.(?:com|ai)$/.test(url.hostname);
}
export function isGoogleUrl(value:unknown){
 const url=trusted(value);
 return !!url&&url.hostname==="accounts.google.com"&&
  ["/o/oauth2/auth","/o/oauth2/v2/auth"].includes(url.pathname)&&!!url.search;
}
/** Providers whose sign-in is a code that runs out. */
export const signsByCode=(kind:string)=>kind==="plan"||kind==="kimi"||kind==="grok";
export function isGrokUrl(value:unknown){
 const url=trusted(value);
 return !!url&&url.hostname==="accounts.x.ai"&&url.pathname==="/oauth2/device";
}
