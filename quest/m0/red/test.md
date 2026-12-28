# [S] Make the release-gating suite test pass on main

## Goal

The release-gating `quest.toml` test `test` passes again in `main`'s scheduled runs. Fix its cause and delete
this quest, or delete it to accept the failure with the decision recorded in that pull request. quest-land
filed it from a red scheduled run and adds each new failing unit or test here; a later green run deletes nothing.

## Plan

Failing units and tests:

- `kodecs-h264-harness::conformance kodecs: ran past 60s, so it was killed`
- `test:kodecs-aac`
- `test:kodecs-aac-harness`
- `test:kodecs-aec`
- `test:kodecs-aec-harness`
- `test:kodecs-flv`
- `test:kodecs-h264`
- `test:kodecs-h264-harness`
- `test:kodecs-h265`
- `test:kodecs-mp4`
- `test:kodecs-mpegts`
- `test:kodecs-nvenc`
- `test:kodecs-opus`
- `test:kodecs-opus-harness`
- `test:kodecs-rtmp`
- `test:kodecs-rtsp`
- `test:kodecs-srt`
- `test:kodecs-v4l`
- `test:kodecs-vaapi`
- `test:kodecs-yuv`

Failed scheduled runs:

- [Nightly run 52348437663 attempt 1](https://github.com/moq-dev/kodecs/actions/runs/52348437663) at `c95495316c281f52a319aea632240435185587bf`: [Full Linux gate](https://github.com/moq-dev/kodecs/actions/runs/52348437663/job/161909524439)
