import { machinesEndpoint } from "../../slices/shared/machines/ui/web";
import { providerBackend } from "../../slices/shared/providers/ui/web";

/** The provider API of an installation: the providers slice over the machines slice's address. */
export const backend = providerBackend(machinesEndpoint);
