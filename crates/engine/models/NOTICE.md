# Models

`selfie_segmentation_landscape.onnx` is MediaPipe Selfie Segmentation (landscape, 256 × 144) by
Google, in the ONNX conversion published at
<https://huggingface.co/onnx-community/mediapipe_selfie_segmentation_landscape> (`onnx/model.onnx`
there, unchanged: SHA-256 `7a0adcfdb1715d3b0ff0f61486d8a181c33f4a208343a5abfccbc6540e872d24`).
Its licence is Apache-2.0; the text is in `LICENSE-Apache-2.0.txt` next to this file. The licence
of the program around it does not apply to the model.

The background effect uses it to tell the person from the room: RGB 0–1 goes in, an alpha mask
of the person comes out. It is compiled into the program.
