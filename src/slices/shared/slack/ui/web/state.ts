import { useResource } from "#api";
import type { Feature } from "@contract";
import { client } from "./client";

export type SlackProps = Partial<Feature> & {
  /** Company pause: every button that changes something is off. */
  paused?: boolean;
};

/** The overview of the service and the actions on it: the loading and failure rules are the platform's. */
export function useSlack(endpoint: string) {
  return useResource(client(endpoint), (api) => api.overview(), endpoint);
}
