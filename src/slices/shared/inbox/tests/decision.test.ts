import { afterEach, expect, test, vi } from "vitest";
import { awaitDecision } from "../ui/web/decision";
afterEach(()=>{vi.unstubAllGlobals();vi.useRealTimers();});
test.each(["blocked", "deferred"])("a %s hire reads its original reply without another send",async(deliveryState)=>{
  vi.useFakeTimers();
  const submit=vi.fn(async()=>"wrong");
  const get=vi.fn().mockResolvedValueOnce(Response.json({deliveryState}))
    .mockResolvedValueOnce(Response.json({deliveryState:"completed",responseText:"approved"}));
  vi.stubGlobal("fetch",get);
  const answer=awaitDecision("mira","hire-1",new AbortController().signal,submit);
  await vi.advanceTimersByTimeAsync(8100);
  expect(await answer).toBe("approved");
  expect(submit).not.toHaveBeenCalled();
  expect(get).toHaveBeenCalledTimes(2);
});
test("the officer is asked once for an absent letter, not when the reader is denied",async()=>{
  const submit=vi.fn(async()=>"approved");
  vi.stubGlobal("fetch",vi.fn().mockResolvedValueOnce(Response.json({},{status:404}))
    .mockResolvedValueOnce(Response.json({},{status:403})));
  const read=()=>awaitDecision("mira","hire-1",new AbortController().signal,submit);
  expect(await read()).toBe("approved");
  await expect(read()).rejects.toThrow();
  expect(submit).toHaveBeenCalledTimes(1);
});
