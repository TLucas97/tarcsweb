import { z } from 'zod';

// Only leaf schemas are in scope, so a layout cannot contain another layout.
export const schema = <T extends Record<string, z.ZodType>>(leaves: T) => z.object({
  title: z.string().optional(),
  takeaway: z.string().trim().min(1),
  block: z.object({ type: z.string() }).passthrough().transform((block, ctx) => {
    const type = block.type;
    if (!Object.hasOwn(leaves, type)) {
      ctx.addIssue({ code: 'custom', path: ['type'], message: 'Expected one non-layout block' });
      return z.NEVER;
    }
    const result = leaves[type].safeParse(block);
    if (!result.success) {
      for (const { path, message } of result.error.issues) ctx.addIssue({ code: 'custom', path, message });
      return z.NEVER;
    }
    return { type: type as keyof T, data: result.data, source: JSON.stringify(block) };
  }),
});
