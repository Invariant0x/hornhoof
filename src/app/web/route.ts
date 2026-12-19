import { machinesEndpoint } from "../../slices/machines/ui/web";
import { providerBackend } from "../../slices/providers/ui/web";

/** The provider API of an installation: the providers slice over the machines slice's address. */
export const backend = providerBackend(machinesEndpoint);
