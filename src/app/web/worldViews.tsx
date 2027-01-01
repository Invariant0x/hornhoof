// The screens of the world, in one module that the host loads only when the server lists a world
// (lazyWorld.tsx). Functions and types of the world stay in world.tsx.
import type { ComponentProps } from "react";
import { api } from "#api";
import { Bridge as Flight } from "../../slices/directions/ship/flight/ui/web";
declare const __HORNHOOF_MOUNTED__: boolean;
const people = typeof __HORNHOOF_MOUNTED__ !== "undefined" && __HORNHOOF_MOUNTED__
  ? undefined
  : (await import("../../slices/directions/ship/life/ui/web")).people;

/** The server names the engine of the bridge, chosen at its start. A host that says nothing has the three.js view. */
const engine = await api<string>("/api/rendercore/engine").catch(() => "three");
const display = engine === "unreal" ? (await import("./UnrealDisplay")).UnrealDisplay : undefined;

/** The bridge with its crew: the people and their bodies are megabytes, so they come with the screen. */
export function Bridge(props: Omit<ComponentProps<typeof Flight>, "crew" | "Display">) {
  return <Flight {...props} crew={people} Display={display} />;
}
export { default as Sound } from "../../slices/directions/ship/sound/ui/web/view";
export { default as Yard } from "../../slices/directions/ship/shipyard/ui/web";
export { default as Decor } from "../../slices/directions/ship/decor/ui/web";
export { default as Life } from "../../slices/directions/ship/routines/ui/web/view";
export { default as Hulls } from "../../slices/directions/ship/hulls/ui/web";
export { default as Ark } from "../../slices/directions/ship/ark/ui/web/view";
export { default as Awakening } from "../../slices/directions/ship/awakening/ui/web/view";
export { HullIntegrityBanner, HullPinGate } from "../../slices/directions/ship/hulls/ui/web";
