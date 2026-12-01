import { BlockList, isIP } from 'node:net';
import { networkInterfaces } from 'node:os';
import type { FastifyRequest } from 'fastify';
import { fromTunnel, isAddressOf } from '../../auth/tunnel.js';
import type { Config } from '../../config.js';
import { UUID } from '../../net/proxy.js';

/* Who a request of the network routes is from. Every door of front and the keeper drops this header when it comes in, so
   only the keeper itself writes it: for its own request, about the machine the app runs on, or with the id of the peer
   machine whose certificate the peer door saw. */
export const VIA = 'x-hornhoof-via';
export const OWN_VIA = 'keeper';
export type Asker = { own: true } | { own: false; machine: string };

/* The keeper passes every visitor's request on from its own address, so the address alone says nothing, and the header
   from any other address is somebody's own words: only both together name the asker. */
export async function askerOf(req: FastifyRequest, config: Config): Promise<Asker | null> {
  const said = String(req.headers[VIA] ?? '').toLowerCase();
  if (said !== OWN_VIA && !UUID.test(said)) return null;
  if (!(await fromTunnel(req, config))) return null;
  return said === OWN_VIA ? { own: true } : { own: false, machine: said };
}

/* The mark of a request a peer machine's keeper made itself. A worker's front door passes anybody's request to the server
   over its peer link, and the peer door names the worker on all of them; it writes this mark only on the ones the
   worker's keeper sent as its own, which no front door lets a visitor write. */
export const KEEPER_MARK = 'x-hornhoof-keeper';

/* The mark of a request a machine's own built-in node sent (#2313). That machine's keeper writes it when front names the
   sender as its node service, and every front door and keeper door takes it off a visitor's. A peer's front door passes
   anybody's request, so the peer's name alone does not say its built-in node asks, and the node key alone, which an owner
   who came to see less may have kept, says nothing of who holds it. */
export const NODE_MARK = 'x-hornhoof-node';
/* The service of an install that runs its built-in node. */
export const NODE_SERVICE = 'node';

/* Whether the address is on a network this container is on, as the services of its own install are. */
function onOwnNetwork(address: string): boolean {
  const family = isIP(address);
  if (family === 0) return false;
  const own = new BlockList();
  for (const nic of Object.values(networkInterfaces()).flat()) {
    if (!nic || nic.internal || !nic.cidr) continue;
    const [network, prefix] = nic.cidr.split('/');
    own.addSubnet(network!, Number(prefix), nic.family === 'IPv4' ? 'ipv4' : 'ipv6');
  }
  return own.check(address, family === 4 ? 'ipv4' : 'ipv6');
}

/* Whether a service of this install, by its name, sent from the address. Docker answers a name it does not know, as
   node on a machine whose built-in node does not run, from the computer's own DNS, which may give that name to a device
   of the local network; so the address must also be on a network of this container (#2313). That is asked first, so a
   visitor from elsewhere costs no lookup. */
export async function isOwnService(name: string | null, address: string): Promise<boolean> {
  return onOwnNetwork(address) && (await isAddressOf(name, address));
}

/* Who asks the routes that are a keeper's alone: this machine's keeper, or a peer machine's keeper and nobody who came
   through that machine. */
export async function keeperAsker(req: FastifyRequest, config: Config): Promise<Asker | null> {
  const who = await askerOf(req, config);
  if (who && !who.own && req.headers[KEEPER_MARK] !== '1') return null;
  return who;
}
