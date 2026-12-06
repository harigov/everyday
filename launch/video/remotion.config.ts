import { Config } from '@remotion/cli/config'

Config.setVideoImageFormat('jpeg')
Config.setJpegQuality(95)
Config.setOverwriteOutput(true)
Config.setConcurrency(8)
// Frame sequences are large; keep the cache sane.
Config.setOffthreadVideoCacheSizeInBytes(2 * 1024 * 1024 * 1024)
