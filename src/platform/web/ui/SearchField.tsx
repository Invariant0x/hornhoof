import type { ComponentPropsWithoutRef } from "react";
import { Search } from "lucide-react";
import s from "./searchField.module.css";

/** A line to search by: `label` is both its name and its placeholder. `className` is its place in a layout;
 *  anything else is the input's own. */
export function SearchField({ value, onChange, label, className = "", ...input }: Omit<ComponentPropsWithoutRef<"input">, "value" | "onChange"> & {
  value: string;
  onChange: (value: string) => void;
  label: string;
}) {
  return (
    <label className={`${s.search} ${className}`}>
      <Search aria-hidden />
      <input {...input} type="search" value={value} placeholder={label} aria-label={label} onChange={(e) => onChange(e.target.value)} />
    </label>
  );
}
