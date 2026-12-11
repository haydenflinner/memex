// Work sharding for the heavy whole-book suites. `test/run.mjs` spawns a
// SHARDED file once per shard with TEST_SHARD/TEST_SHARDS set; run
// standalone (`node test/chapters.test.ts`, no env) the shard covers
// everything, exactly like before.
//
// Shard by *item index* into the sorted file list (not by a hash of the
// name) so adding a file never leaves it uncovered.
export const shardIndex = Number(process.env.TEST_SHARD ?? 0);
export const shardCount = Number(process.env.TEST_SHARDS ?? 1);
export const inShard = (i: number) => i % shardCount === shardIndex;
// Book-global checks (links-resolve totals, "no thin pages") belong on one
// shard only. Running them in all N would just print duplicates.
export const isShard0 = shardIndex === 0;
