// The screens of the world as lazy components: nothing of the world is loaded until one of them is drawn,
// and the host draws them only when the server lists a world (shell.tsx). No registry, no lookup by id.
import { lazy, Suspense, type Attributes, type ComponentProps, type ComponentType } from "react";

type Views = typeof import("./worldViews");

function late<K extends keyof Views>(name: K) {
  type Props = ComponentProps<Views[K]> & Attributes;
  const Screen = lazy(async () => ({ default: (await import("./worldViews"))[name] })) as unknown as ComponentType<Props>;
  return function Late(props: Props) {
    return (
      <Suspense fallback={null}>
        <Screen {...props} />
      </Suspense>
    );
  };
}

export const Bridge = late("Bridge");
export const Sound = late("Sound");
export const Yard = late("Yard");
export const Decor = late("Decor");
export const Life = late("Life");
export const Hulls = late("Hulls");
export const Ark = late("Ark");
export const Awakening = late("Awakening");
export const HullIntegrityBanner = late("HullIntegrityBanner");
export const HullPinGate = late("HullPinGate");
