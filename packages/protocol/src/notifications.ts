import { z } from 'zod';

import { NOTIFICATION_NAMES } from './notification-names.js';
export { NOTIFICATION_NAMES };

export type NotificationSource = keyof typeof NOTIFICATION_NAMES;
export const NotificationSourceSchema = z.enum(Object.keys(NOTIFICATION_NAMES) as [NotificationSource, ...NotificationSource[]]);
export const NotificationSchema = z.object({
  source: NotificationSourceSchema,
  tasks: z.array(z.object({ id: z.string(), number: z.number().int().positive() })),
  /* The line beside a notice's source in every language it was written in; English always. */
  detail: z.object({ en: z.string() }).catchall(z.string().optional()).optional(),
});
export type Notification = z.infer<typeof NotificationSchema>;
