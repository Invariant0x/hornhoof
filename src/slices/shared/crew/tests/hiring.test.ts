import { expect, test, vi } from "vitest";
import type { Directory, Member } from "@contract";
import { configureHire, dropHire, nameTaken, queueNewMembers, stageHire } from "../ui/web/hiring";
const officer: Member={ id:"mira",kind:"agent",role:"Coordinator",name:"Lara",subscriptionId:"main"};
const team: Directory={
  machines:[{id:"local",name:"Office",platform:"Docker",online:true}],
  members:[{id:"owner",kind:"human",name:"Owner",role:"Captain"},officer],
  subscriptions:[{id:"main",provider:"Antigravity",name:"Plan",profileId:"p",machineId:"local",ownerId:"owner",enabled:true}]
};
const person: Member={id:"watch",kind:"agent",name:"Sofia",role:"Operations",machineId:"local",subscriptionId:"main"};
const staged=queueNewMembers(team,{...team,members:[...team.members,person]});
const request=staged.hiring![0]!;
const valid = {model:"actual",effort:"high",instructions:"Verify progress before intervening."};
const ports=(answer:unknown)=>({
  list:vi.fn(async()=>[{id:"actual",name:"Model returned by the CLI",efforts:["medium","high"] as const,default:false}]),
  decide:vi.fn(async()=>JSON.stringify(answer)),
});
test("a candidate is not a member until the first officer answers from the selected catalog",async()=>{
  expect(staged.members).toEqual(team.members);
  expect(stageHire(staged,person)).toBe(staged);
  // The card refuses the name: such a hire would be dropped without a word.
  expect(nameTaken(staged," sofia ")).toBe(true);
  expect(nameTaken(staged,"Sofia","watch")).toBe(false);
  const calls=ports(valid);
  const configured=await configureHire(staged,request,[],calls,new AbortController().signal);
  expect(calls.decide).toHaveBeenCalledTimes(1);
  expect(configured).toMatchObject({id:"watch",model:"actual",effort:"high",prompt:valid.instructions});
});
test.each([{},null,{...valid,model:"obsolete"},{...valid,effort:"xhigh"},{...valid,effort:null}])("no automatic substitute on invalid approval %j",async choice=>{
  expect(await configureHire(staged,request,[],ports(choice),new AbortController().signal)).toBeUndefined();
});
// F55: a connection with its own model has no list to choose from, and the hire has no terminal to ask yet.
test("a hire on a connection with its own model needs no choice of model",async()=>{
  const own={...team,subscriptions:[{...team.subscriptions[0]!,provider:"Local"}]};
  const calls=ports(valid);
  expect(await configureHire(own,request,[],calls,new AbortController().signal)).toEqual(request.person);
  expect(calls.decide).not.toHaveBeenCalled();
});

test("a hire that failed leaves the queue and takes its candidate with it", () => {
  const person = { id: "s", kind: "agent", name: "Sofia" } as Member;
  const other = { id: "t", kind: "agent", name: "Tom" } as Member;
  const team = { members: [other], machines: [], subscriptions: [],
    hiring: [{ id: "h", person, profileId: "p", unfit: true }, { id: "k", person: other, profileId: "p" }] } as Directory;
  expect(dropHire(team, "h").hiring?.map((hire) => hire.id)).toEqual(["k"]);
  expect(dropHire(team, "h").members).toEqual([other]);
});
