//! メニューから開ける約10秒のサンプル作品。

use std::sync::Arc;

use ez_core::{
    Assign, BinaryOp, Block, BlockId, Builtin, Costume, Expr, Output, Place, Project, Section,
    Stage, Stmt, Timeline, Var, VarKind,
};

use crate::archive::Assets;

fn num(value: f64) -> Expr {
    Expr::Num { value }
}

fn text(value: &str) -> Expr {
    Expr::Text {
        value: value.to_owned(),
    }
}

fn boolean(value: bool) -> Expr {
    Expr::Bool { value }
}

fn read(name: &str) -> Expr {
    Expr::Read {
        place: Place {
            var: name.to_owned(),
            index: None,
        },
    }
}

fn binary(kind: BinaryOp, a: Expr, b: Expr) -> Expr {
    Expr::Binary {
        kind,
        a: Box::new(a),
        b: Box::new(b),
    }
}

fn block(id: u32, stmt: Stmt) -> Block {
    Block {
        id: BlockId(id),
        stmt,
    }
}

fn output(name: &str) -> Output {
    Output {
        to: Place {
            var: name.to_owned(),
            index: None,
        },
        how: Assign::Set,
    }
}

fn builtin(id: u32, kind: Builtin, args: Vec<Option<Expr>>, outputs: Vec<Output>) -> Block {
    block(
        id,
        Stmt::Builtin {
            builtin: kind,
            args,
            outputs,
        },
    )
}

fn easing(id: u32, start: f64, length: f64, from: f64, to: f64, output_to: &str) -> Block {
    builtin(
        id,
        Builtin::Easing,
        vec![
            Some(text("InOut")),
            Some(num(start)),
            Some(num(length)),
            Some(num(from)),
            Some(num(to)),
            None,
            Some(num(3.0)),
            None,
        ],
        vec![output(output_to)],
    )
}

fn scalar(name: &str) -> Var {
    Var {
        name: name.to_owned(),
        kind: VarKind::Scalar,
    }
}

fn costume(name: &str, file: &str, width: f64, height: f64) -> Costume {
    Costume {
        name: name.to_owned(),
        file: file.to_owned(),
        center: [width / 2.0, height / 2.0],
        size: [width, height],
    }
}

fn insert_asset(assets: &mut Assets, name: &str, svg: &str) {
    assets.insert(
        name.to_owned(),
        Arc::from(svg.as_bytes().to_vec().into_boxed_slice()),
    );
}

const ORB_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120" viewBox="0 0 120 120"><circle cx="60" cy="60" r="54" fill="#4c97ff"/><circle cx="60" cy="60" r="38" fill="#855cd6" opacity="0.55"/><circle cx="42" cy="36" r="15" fill="#ffffff" opacity="0.65"/></svg>"##;
const TITLE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="72" viewBox="0 0 320 72"><text x="160" y="50" text-anchor="middle" font-family="Helvetica Neue, Arial, sans-serif" font-size="48" font-weight="700" fill="#ffffff">1zengine</text></svg>"##;
const BETA_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="56" viewBox="0 0 160 56"><text x="80" y="39" text-anchor="middle" font-family="Helvetica Neue, Arial, sans-serif" font-size="34" font-weight="700" fill="#ffffff">BETA</text></svg>"##;

pub fn project_assets() -> (Project, Assets) {
    let project = Project {
        format: ez_core::FORMAT,
        name: "サンプル".to_owned(),
        stage: Stage {
            width: 480,
            height: 360,
            fps: 60.0,
        },
        timeline: Timeline {
            bpm: 120.0,
            offset: 0.0,
            end: 20.0,
            music: None,
            sync: Vec::new(),
            sections: vec![
                Section {
                    name: "立ち上がり".to_owned(),
                    start: 0.0,
                    end: 8.0,
                    fps: None,
                },
                Section {
                    name: "展開".to_owned(),
                    start: 8.0,
                    end: 20.0,
                    fps: None,
                },
            ],
            lyrics: Vec::new(),
        },
        vars: vec![
            scalar("camera.x"),
            scalar("camera.zoom"),
            scalar("title.x"),
            scalar("title.ghost"),
            scalar("beta.ghost"),
            scalar("orb.x"),
            scalar("orb.y"),
            scalar("orb.size"),
            scalar("line.growth"),
            scalar("arc.start"),
            scalar("arc.sweep"),
        ],
        functions: Vec::new(),
        init: Vec::new(),
        frame: vec![
            easing(1, 0.0, 6.0, 1.35, 1.0, "camera.zoom"),
            easing(2, 0.0, 5.0, -35.0, 0.0, "camera.x"),
            easing(3, 0.0, 4.0, -260.0, 0.0, "title.x"),
            easing(4, 1.0, 3.0, 100.0, 0.0, "title.ghost"),
            easing(5, 4.0, 6.0, -150.0, 105.0, "orb.x"),
            easing(6, 4.0, 6.0, -70.0, 45.0, "orb.y"),
            easing(7, 4.0, 6.0, 40.0, 100.0, "orb.size"),
            easing(8, 6.0, 5.0, 0.0, 1.0, "line.growth"),
            easing(9, 8.0, 8.0, 0.0, 360.0, "arc.start"),
            easing(10, 8.0, 5.0, 20.0, 280.0, "arc.sweep"),
            easing(11, 10.0, 4.0, 100.0, 0.0, "beta.ghost"),
            builtin(
                12,
                Builtin::Line,
                vec![
                    Some(num(-180.0)),
                    Some(num(-95.0)),
                    Some(binary(
                        BinaryOp::Add,
                        num(-180.0),
                        binary(BinaryOp::Mul, num(360.0), read("line.growth")),
                    )),
                    Some(num(-95.0)),
                    Some(num(7.0)),
                    Some(num(60.0)),
                    Some(num(80.0)),
                    Some(num(85.0)),
                    Some(num(0.0)),
                    Some(boolean(false)),
                    Some(boolean(false)),
                    Some(boolean(false)),
                ],
                Vec::new(),
            ),
            builtin(
                13,
                Builtin::Arc,
                vec![
                    Some(read("orb.x")),
                    Some(read("orb.y")),
                    Some(read("arc.start")),
                    Some(binary(BinaryOp::Add, read("arc.start"), read("arc.sweep"))),
                    Some(num(48.0)),
                    Some(num(68.0)),
                    Some(num(78.0)),
                    Some(num(75.0)),
                    Some(num(90.0)),
                    Some(num(0.0)),
                    Some(boolean(false)),
                ],
                Vec::new(),
            ),
            builtin(
                14,
                Builtin::Queue,
                vec![
                    Some(read("orb.x")),
                    Some(read("orb.y")),
                    Some(num(90.0)),
                    Some(read("orb.size")),
                    Some(text("Orb")),
                    Some(boolean(false)),
                    Some(boolean(false)),
                ],
                Vec::new(),
            ),
            builtin(
                15,
                Builtin::Shockwave,
                vec![
                    Some(text("Circle")),
                    Some(num(8.0)),
                    Some(num(4.0)),
                    Some(num(0.0)),
                    Some(num(0.0)),
                    Some(num(90.0)),
                    Some(num(150.0)),
                    Some(num(0.0)),
                    Some(num(58.0)),
                    Some(num(85.0)),
                    Some(num(90.0)),
                    Some(num(10.0)),
                    Some(boolean(false)),
                    Some(num(2.0)),
                    Some(num(60.0)),
                    Some(num(80.0)),
                    Some(num(95.0)),
                    Some(num(0.0)),
                    Some(boolean(false)),
                ],
                Vec::new(),
            ),
            builtin(
                16,
                Builtin::Shockwave,
                vec![
                    Some(text("Rect")),
                    Some(num(14.0)),
                    Some(num(3.0)),
                    Some(num(0.0)),
                    Some(num(0.0)),
                    Some(num(90.0)),
                    Some(num(120.0)),
                    Some(num(8.0)),
                    Some(num(0.0)),
                    Some(num(0.0)),
                    Some(num(100.0)),
                    Some(num(20.0)),
                    Some(boolean(true)),
                    Some(num(0.0)),
                    Some(num(0.0)),
                    Some(num(100.0)),
                    Some(num(100.0)),
                    Some(num(0.0)),
                    Some(boolean(false)),
                ],
                Vec::new(),
            ),
            builtin(
                17,
                Builtin::HsvaQueue,
                vec![
                    Some(read("title.x")),
                    Some(num(45.0)),
                    Some(num(90.0)),
                    Some(num(100.0)),
                    Some(text("Title")),
                    Some(boolean(false)),
                    Some(boolean(true)),
                    Some(num(60.0)),
                    Some(num(65.0)),
                    Some(num(55.0)),
                    Some(read("title.ghost")),
                ],
                Vec::new(),
            ),
            builtin(
                18,
                Builtin::HsvaQueue,
                vec![
                    Some(num(105.0)),
                    Some(num(-3.0)),
                    Some(num(90.0)),
                    Some(num(72.0)),
                    Some(text("Beta")),
                    Some(boolean(false)),
                    Some(boolean(true)),
                    Some(num(0.0)),
                    Some(num(0.0)),
                    Some(num(35.0)),
                    Some(read("beta.ghost")),
                ],
                Vec::new(),
            ),
        ],
        costumes: vec![
            costume("Orb", "sample_orb.svg", 120.0, 120.0),
            costume("Title", "sample_title.svg", 320.0, 72.0),
            costume("Beta", "sample_beta.svg", 160.0, 56.0),
        ],
        sounds: Vec::new(),
    };

    let mut assets = Assets::default();
    insert_asset(&mut assets, "sample_orb.svg", ORB_SVG);
    insert_asset(&mut assets, "sample_title.svg", TITLE_SVG);
    insert_asset(&mut assets, "sample_beta.svg", BETA_SVG);
    (project, assets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ez_file::EzFile;

    fn sample_file() -> EzFile {
        let (project, assets) = project_assets();
        EzFile {
            project,
            assets: assets
                .iter()
                .map(|(name, bytes)| (name.to_owned(), Arc::clone(bytes)))
                .collect(),
        }
    }

    #[test]
    fn archive_roundtrip() {
        let file = sample_file();
        let bytes = file.write().unwrap();
        let read = EzFile::read(&bytes).unwrap();
        assert_eq!(read, file);
    }

    #[test]
    fn sb3_builds() {
        let file = sample_file();
        let built = ez_build::build(&file, &ez_build::BuildOptions::default())
            .unwrap_or_else(|errors| panic!("sb3をビルドできません: {errors:?}"));
        assert!(!built.sb3.is_empty());
    }
}
