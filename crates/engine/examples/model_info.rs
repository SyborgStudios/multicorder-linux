//! Ein- und Ausgänge des Segmentierungsmodells zeigen.
use tract_onnx::prelude::*;
fn main() -> TractResult<()> {
    let model = tract_onnx::onnx().model_for_read(&mut &include_bytes!("../models/selfie_segmentation_landscape.onnx")[..])?;
    for (i, o) in model.input_outlets()?.iter().enumerate() {
        println!("Eingang {i}: {} {:?}", model.node(o.node).name, model.outlet_fact(*o)?);
    }
    for (i, o) in model.output_outlets()?.iter().enumerate() {
        println!("Ausgang {i}: {} {:?}", model.node(o.node).name, model.outlet_fact(*o)?);
    }
    Ok(())
}
