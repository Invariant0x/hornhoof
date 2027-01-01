import s from "./count.module.css";

/** How many wait: the number in a round mark. It is not read aloud: what it stands on says it in words. */
export function Count({ value, className = "" }: { value: number; className?: string }) {
  return <b aria-hidden="true" data-count="" className={`${s.count} ${className}`}>{value > 99 ? "99+" : value}</b>;
}
