//! 標準ブロックの展開。

use ez_core::{Assign, BinaryOp, Builtin, Clock, Expr, MathOp, Output, Place};

use crate::generate::{
    Ctx, EFF_BRIGHT, EFF_COLOR, EFF_GHOST, EFF_NAMES, EffectOverride, FlagSpec, Gen, Track,
};
use crate::ir::{
    ConstVal, SExpr, SStmt, binary, s_add, s_and, s_contains, s_div, s_eq, s_gt, s_join, s_length,
    s_lt, s_math, s_mod, s_mul, s_not, s_or, s_pow, s_sub, scratch_mod,
};
use crate::shapes::ShockwaveNeed;

const LOG2_10: f64 = 3.321928094887363;

#[derive(Clone, Debug)]
struct HsvaParams {
    h: SExpr,
    s: SExpr,
    v: SExpr,
    a: SExpr,
}

#[derive(Clone, Debug)]
struct EaseParams {
    start: SExpr,
    length: SExpr,
    from: SExpr,
    to: SExpr,
    offset: SExpr,
    power: SExpr,
    speed: SExpr,
}

#[derive(Clone, Debug)]
struct EaseTarget {
    place: Place,
    index: Option<SExpr>,
}

fn direction_s(x1: SExpr, y1: SExpr, x2: SExpr, y2: SExpr) -> SExpr {
    let atan_part = s_math(
        MathOp::Atan,
        s_div(s_sub(x2.clone(), x1.clone()), s_sub(y2.clone(), y1.clone())),
    );
    let adjust = s_mul(s_gt(y1, y2), SExpr::Num(180.0));
    s_add(atan_part, adjust)
}

impl<'a> Gen<'a> {
    fn write_output(
        &mut self,
        ctx: &Ctx,
        outputs: &[Output],
        index: usize,
        value: SExpr,
    ) -> Vec<SStmt> {
        match outputs.get(index) {
            Some(output) => self.assign_place(ctx, &output.to, output.how, value, None),
            None => Vec::new(),
        }
    }

    fn known_costume(&self, name: &str) -> bool {
        self.project().costumes.iter().any(|c| c.name == name)
    }

    /// 定数コスチューム名の検査。描かない場合は `Some(())` を返す。
    fn costume_const_skip(&mut self, expr: &Expr) -> Option<()> {
        let name = crate::generate::const_eval(expr).map(|v| v.to_scratch_string());
        if let Some(name) = name {
            if name.is_empty() {
                self.warn("Skipped the stamp because the costume name is empty");
                return Some(());
            }
            if !self.known_costume(&name) {
                self.warn(format!("Costume not found: {name}"));
                return Some(());
            }
        }
        None
    }

    fn shared_builtin_def(&mut self, builtin: Builtin, key: &str, args: &[Expr]) -> usize {
        if let Some(def) = self.builtin_proc_defs.get(key) {
            return *def;
        }
        let serial = self.builtin_proc_defs.len();
        let def_pos = self.extra_defs.len();
        let def_index = self.extra_def_base + def_pos;
        self.builtin_proc_defs.insert(key.to_owned(), def_index);

        let positions = crate::generate::Gen::shared_builtin_positions(builtin);
        let baked = |pos: usize| {
            positions.contains(&pos) && crate::generate::const_eval(&args[pos]).is_some()
        };
        let mut direct_params = Vec::new();
        for pos in 0..builtin.params().len() {
            if !baked(pos) {
                direct_params.push(format!("p{pos}"));
            }
        }
        let placeholders = " %s".repeat(direct_params.len());
        let proccode = format!("~b{serial}{placeholders}");
        let arg_ids = (0..direct_params.len())
            .map(|_| self.next_id())
            .collect::<Vec<_>>();
        self.extra_defs.push(crate::ir::DefInfo {
            proccode,
            direct_params: direct_params.clone(),
            arg_ids,
            warp: true,
            body: Vec::new(),
        });

        let mut body_args = Vec::new();
        for (pos, arg) in args.iter().enumerate().take(builtin.params().len()) {
            if baked(pos) {
                body_args.push(arg.clone());
            } else {
                body_args.push(Expr::Arg {
                    name: format!("p{pos}"),
                });
            }
        }
        let ctx = Ctx {
            func: None,
            in_loop: 0,
            proc_args: true,
        };
        let mut proc_track = Track::unknown();
        self.suppress_shape_needs += 1;
        let body = match builtin {
            Builtin::Line => self.gen_line(&body_args, &ctx, &mut proc_track),
            Builtin::Arc => self.gen_arc_builtin(&body_args, &ctx, &mut proc_track),
            Builtin::Shape => self.gen_shape(&body_args, &ctx, &mut proc_track),
            _ => Vec::new(),
        };
        self.suppress_shape_needs -= 1;
        self.extra_defs[def_pos].body = body;
        def_index
    }

    #[allow(clippy::too_many_arguments)]
    fn shared_flag_dispatch(
        &mut self,
        builtin: Builtin,
        args: &[Expr],
        flag_positions: &[usize],
        flag_exprs: &[SExpr],
        depth: usize,
        positions: &[usize],
        ctx: &Ctx,
    ) -> Vec<SStmt> {
        if depth == flag_positions.len() {
            let key = self
                .shared_builtin_key(builtin, args)
                .expect("missing key for shared builtin block");
            let def = self.shared_builtin_def(builtin, &key, args);
            let mut call_args = Vec::new();
            for (pos, arg) in args.iter().enumerate().take(builtin.params().len()) {
                let is_baked =
                    positions.contains(&pos) && crate::generate::const_eval(arg).is_some();
                if !is_baked {
                    call_args.push(self.lower_ez(arg, ctx));
                }
            }
            return vec![SStmt::Call {
                def,
                args: call_args,
            }];
        }
        let pos = flag_positions[depth];
        let mut true_args = args.to_vec();
        true_args[pos] = Expr::Bool { value: true };
        let mut false_args = args.to_vec();
        false_args[pos] = Expr::Bool { value: false };
        let then = self.shared_flag_dispatch(
            builtin,
            &true_args,
            flag_positions,
            flag_exprs,
            depth + 1,
            positions,
            ctx,
        );
        let els = self.shared_flag_dispatch(
            builtin,
            &false_args,
            flag_positions,
            flag_exprs,
            depth + 1,
            positions,
            ctx,
        );
        vec![SStmt::If {
            cond: flag_exprs[depth].clone(),
            then,
            els,
        }]
    }

    fn record_shared_builtin_need(&mut self, builtin: Builtin, args: &[Expr], ctx: &Ctx) {
        match builtin {
            Builtin::Line => {
                let weighted = crate::generate::const_eval(&args[9]).map(|v| v.to_bool());
                let shadow = crate::generate::const_eval(&args[10]).map(|v| v.to_bool());
                let weighted_possible = weighted != Some(false);
                let shadow_possible = weighted != Some(true) && shadow != Some(false);
                let normal_possible = weighted != Some(true) && shadow != Some(true);
                if weighted_possible {
                    self.needs.arc = true;
                    if self.suppress_shape_needs == 0 {
                        self.needs.arc_a_all = true;
                    }
                }
                if shadow_possible {
                    self.needs.shadow = true;
                }
                if normal_possible {
                    self.needs.line = true;
                    if self.suppress_shape_needs == 0 {
                        match Self::line_level(&args[..5]) {
                            Some(Some(level)) => {
                                self.needs.line_levels.insert(level);
                            }
                            Some(None) => {}
                            None => self.needs.line_all = true,
                        }
                    }
                }
            }
            Builtin::Arc => {
                self.needs.arc = true;
                let start = self.lower_ez(&args[2], ctx);
                let end = self.lower_ez(&args[3], ctx);
                let inn = self.lower_ez(&args[4], ctx);
                let out_s = self.lower_ez(&args[5], ctx);
                self.record_arc_need(&start, &end, &inn, &out_s);
            }
            Builtin::Shape => {
                let shape_const =
                    crate::generate::const_eval(&args[0]).map(|v| v.to_scratch_string());
                if let Some(name) = shape_const.as_deref()
                    && !["Rect", "Hex", "StarA", "StarB", "Arrow"].contains(&name)
                {
                    return;
                }
                self.needs.shape = true;
                if let Some(name) = shape_const.as_deref()
                    && !self.needs.shape_kinds.contains(&name.to_owned())
                {
                    self.needs.shape_kinds.push(name.to_owned());
                }
                let inn = self.lower_ez(&args[3], ctx);
                let out_s = self.lower_ez(&args[4], ctx);
                self.record_shape_need(shape_const.as_deref(), &inn, &out_s);
            }
            _ => {}
        }
    }

    fn try_shared_builtin(
        &mut self,
        builtin: Builtin,
        args: &[Expr],
        ctx: &Ctx,
        track: &mut Track,
    ) -> Option<Vec<SStmt>> {
        if !matches!(builtin, Builtin::Line | Builtin::Arc | Builtin::Shape) {
            return None;
        }
        let key = self.shared_builtin_key(builtin, args)?;
        if self.builtin_use_counts.get(&key).copied().unwrap_or(0) < 2 {
            return None;
        }
        let positions = crate::generate::Gen::shared_builtin_positions(builtin);
        self.record_shared_builtin_need(builtin, args, ctx);
        let flag_positions = positions
            .iter()
            .copied()
            .filter(|&pos| {
                matches!(builtin.params()[pos].kind, ez_core::ParamKind::Flag)
                    && crate::generate::const_eval(&args[pos]).is_none()
            })
            .collect::<Vec<_>>();
        let mut prefix = self.effect_catchup_only(ctx, track, &[3, 4, 5, 6]);
        // 線は魚眼を使わない。
        let overwritten = if builtin == Builtin::Line { 0..3 } else { 0..4 };
        if !flag_positions.is_empty() {
            let mut flag_exprs = Vec::new();
            for &pos in &flag_positions {
                let key = format!("share_flag_{pos}");
                let desired = format!("~share_flag{pos}");
                let place = self.temp(&key, &desired, false);
                let value = self.lower_ez(&args[pos], ctx);
                prefix.push(self.set_temp_pub(&place, value));
                flag_exprs.push(place);
            }
            prefix.extend(self.shared_flag_dispatch(
                builtin,
                args,
                &flag_positions,
                &flag_exprs,
                0,
                positions,
                ctx,
            ));
            track.overwritten(overwritten);
            return Some(prefix);
        }
        let def = self.shared_builtin_def(builtin, &key, args);
        let mut call_args = Vec::new();
        for (pos, arg) in args.iter().enumerate().take(builtin.params().len()) {
            let is_baked = positions.contains(&pos) && crate::generate::const_eval(arg).is_some();
            if !is_baked {
                call_args.push(self.lower_ez(arg, ctx));
            }
        }
        prefix.push(SStmt::Call {
            def,
            args: call_args,
        });
        track.overwritten(overwritten);
        Some(prefix)
    }

    pub fn gen_builtin(
        &mut self,
        builtin: Builtin,
        raw_args: &[Option<Expr>],
        outputs: &[Output],
        ctx: &Ctx,
        track: &mut Track,
        block_id: u32,
    ) -> Vec<SStmt> {
        if raw_args.len() > builtin.params().len() {
            self.error(format!(
                "{} has the wrong number of arguments",
                builtin.label()
            ));
        }
        let args = self.builtin_args(builtin, raw_args);
        if let Some(shared) = self.try_shared_builtin(builtin, &args, ctx, track) {
            return shared;
        }
        let out = match builtin {
            Builtin::Queue => self.gen_queue(&args, ctx, track),
            Builtin::HsvaQueue => self.gen_hsva_queue(&args, ctx, track),
            Builtin::Effect => self.apply_effect(&args, 7, ctx, track),
            Builtin::Cbg => self.apply_effect(&args, 3, ctx, track),
            Builtin::Easing => self.gen_easing(&args, outputs, ctx, track),
            Builtin::BatchEasing => self.gen_batch(&args, outputs, ctx, track),
            Builtin::Line => self.gen_line(&args, ctx, track),
            Builtin::Arc => self.gen_arc_builtin(&args, ctx, track),
            Builtin::Shape => self.gen_shape(&args, ctx, track),
            Builtin::Shockwave => self.gen_shockwave(&args, ctx, track, block_id),
            Builtin::Rotate => {
                let x = self.lower_ez(&args[0], ctx);
                let y = self.lower_ez(&args[1], ctx);
                let angle = self.lower_ez(&args[2], ctx);
                let scale = self.lower_ez(&args[3], ctx);
                let cos_a = s_math(MathOp::Cos, angle.clone());
                let sin_a = s_math(MathOp::Sin, angle);
                let rx = s_mul(
                    scale.clone(),
                    s_add(
                        s_mul(x.clone(), cos_a.clone()),
                        s_mul(y.clone(), sin_a.clone()),
                    ),
                );
                let ry = s_mul(scale, s_sub(s_mul(y, cos_a), s_mul(x, sin_a)));
                let mut out = self.write_output(ctx, outputs, 0, rx);
                out.extend(self.write_output(ctx, outputs, 1, ry));
                out
            }
            Builtin::Distance => {
                let x1 = self.lower_ez(&args[0], ctx);
                let y1 = self.lower_ez(&args[1], ctx);
                let x2 = self.lower_ez(&args[2], ctx);
                let y2 = self.lower_ez(&args[3], ctx);
                let dx = s_sub(x2, x1);
                let dy = s_sub(y2, y1);
                let value = s_math(
                    MathOp::Sqrt,
                    s_add(s_mul(dx.clone(), dx), s_mul(dy.clone(), dy)),
                );
                self.write_output(ctx, outputs, 0, value)
            }
            Builtin::Direction => {
                let x1 = self.lower_ez(&args[0], ctx);
                let y1 = self.lower_ez(&args[1], ctx);
                let x2 = self.lower_ez(&args[2], ctx);
                let y2 = self.lower_ez(&args[3], ctx);
                let value = direction_s(x1, y1, x2, y2);
                self.write_output(ctx, outputs, 0, value)
            }
            Builtin::Clamp => {
                let value = self.lower_ez(&args[0], ctx);
                let min = self.lower_ez(&args[1], ctx);
                let max = self.lower_ez(&args[2], ctx);
                let t = self.temp("clamp_t", "~clamp", true);
                let mut out = vec![self.set_temp_pub(&t, value)];
                out.push(SStmt::If {
                    cond: s_lt(t.clone(), min.clone()),
                    then: vec![self.set_temp_pub(&t, min)],
                    els: Vec::new(),
                });
                out.push(SStmt::If {
                    cond: s_gt(t.clone(), max.clone()),
                    then: vec![self.set_temp_pub(&t, max)],
                    els: Vec::new(),
                });
                out.extend(self.write_output(ctx, outputs, 0, t));
                out
            }
            Builtin::Bezier => self.gen_bezier(&args, outputs, ctx),
        };
        let count = out
            .iter()
            .map(crate::generate::sstmt_block_count)
            .sum::<usize>();
        *self
            .builtin_block_counts
            .entry(builtin.label().to_owned())
            .or_insert(0) += count;
        out
    }

    fn set_temp_pub(&self, place: &SExpr, value: SExpr) -> SStmt {
        match place {
            SExpr::Var { id, name, .. } => SStmt::SetVar {
                id: id.clone(),
                name: name.clone(),
                value,
            },
            _ => SStmt::SetVar {
                id: String::new(),
                name: String::new(),
                value,
            },
        }
    }

    fn static_costume_values(&self, expr: &Expr) -> Option<Vec<String>> {
        if let Some(value) = crate::generate::const_eval(expr) {
            return Some(vec![value.to_scratch_string()]);
        }
        let Expr::Binary {
            kind: ez_core::BinaryOp::Join,
            a,
            b,
        } = expr
        else {
            return None;
        };
        let prefix = crate::generate::const_eval(a)?.to_scratch_string();
        let values = self.small_costume_values(b)?;
        Some(
            values
                .into_iter()
                .map(|value| format!("{prefix}{value}"))
                .collect(),
        )
    }

    /// 実行時に決まるコスチュームは、あるときだけ切り替える。
    /// ない名前では直前の絵や番号のコスチュームを使わない。
    fn guard_dynamic_costume(
        &mut self,
        source: &Expr,
        costume: SExpr,
        stmts: Vec<SStmt>,
    ) -> Vec<SStmt> {
        if stmts.is_empty() || crate::generate::const_eval(source).is_some() {
            return stmts;
        }
        if let Some(values) = self.static_costume_values(source)
            && values.iter().all(|value| self.known_costume(value))
        {
            let numeric_like = values.iter().any(|value| {
                value.trim().is_empty() || !ez_core::cast::parse_number(value).is_nan()
            });
            if !numeric_like {
                return stmts;
            }
            let mut out = vec![SStmt::SwitchCostume {
                costume: SExpr::Text(crate::BLANK_COSTUME_NAME.to_owned()),
            }];
            out.extend(stmts);
            return out;
        }
        let (id, name) = self.costume_names_list();
        let exists = SExpr::ListContains {
            id,
            name,
            item: Box::new(costume),
        };
        let mut then = vec![SStmt::SwitchCostume {
            costume: SExpr::Text(crate::BLANK_COSTUME_NAME.to_owned()),
        }];
        then.extend(stmts);
        vec![SStmt::If {
            cond: exists,
            then,
            els: Vec::new(),
        }]
    }

    fn gen_queue(&mut self, args: &[Expr], ctx: &Ctx, track: &mut Track) -> Vec<SStmt> {
        self.record_costume_for(&args[4], ctx, false);
        if self.costume_const_skip(&args[4]).is_some() {
            return Vec::new();
        }
        let coords = (
            self.lower_ez(&args[0], ctx),
            self.lower_ez(&args[1], ctx),
            self.lower_ez(&args[2], ctx),
            self.lower_ez(&args[3], ctx),
        );
        let costume = self.lower_ez(&args[4], ctx);
        let no_cam = self.flag_spec_pub(&args[5], ctx);
        let no_color = self.flag_spec_pub(&args[6], ctx);
        let dynamic_costume = crate::generate::const_eval(&args[4]).is_none();
        let entry = track.clone();
        let stmts = self.stamp_queue_core(
            ctx,
            track,
            coords,
            costume.clone(),
            &no_cam,
            &no_color,
            &EffectOverride::default(),
        );
        if dynamic_costume {
            let after = track.clone();
            *track = Track::merge(&entry, &after);
        }
        self.guard_dynamic_costume(&args[4], costume, stmts)
    }

    fn gen_hsva_queue(&mut self, args: &[Expr], ctx: &Ctx, track: &mut Track) -> Vec<SStmt> {
        self.record_costume_for(&args[4], ctx, true);
        if self.costume_const_skip(&args[4]).is_some() {
            return Vec::new();
        }
        let coords = (
            self.lower_ez(&args[0], ctx),
            self.lower_ez(&args[1], ctx),
            self.lower_ez(&args[2], ctx),
            self.lower_ez(&args[3], ctx),
        );
        let costume = self.lower_ez(&args[4], ctx);
        let no_cam = self.flag_spec_pub(&args[5], ctx);
        let no_hue = self.flag_spec_pub(&args[6], ctx);
        let hp = HsvaParams {
            h: self.lower_ez(&args[7], ctx),
            s: self.lower_ez(&args[8], ctx),
            v: self.lower_ez(&args[9], ctx),
            a: self.lower_ez(&args[10], ctx),
        };
        let dynamic_costume = crate::generate::const_eval(&args[4]).is_none();
        let entry = track.clone();
        let stmts = self.hsva_stamp(
            ctx,
            track,
            coords,
            costume.clone(),
            &hp,
            &no_cam,
            &no_hue,
            None,
        );
        if dynamic_costume {
            let after = track.clone();
            *track = Track::merge(&entry, &after);
        }
        self.guard_dynamic_costume(&args[4], costume, stmts)
    }

    /// 効果の値を先頭から `count` 個だけ決める。式の値が描く前に変わっても困らないよう、
    /// 定数でない値は一時変数に取っておく。
    fn apply_effect(
        &mut self,
        args: &[Expr],
        count: usize,
        ctx: &Ctx,
        track: &mut Track,
    ) -> Vec<SStmt> {
        let mut out = Vec::new();
        for (i, arg) in args.iter().enumerate().take(count) {
            let value = self.lower_ez(arg, ctx);
            let before = track.ez[i].take();
            if value.const_val().is_some() {
                track.ez[i] = Some(if i == EFF_COLOR {
                    self.color_effect(value.clone())
                } else {
                    value.clone()
                });
                track.synced[i] &= track.ez[i] == before;
            } else {
                track.use_effect_var(i);
                track.synced[i] = false;
            }
            out.extend(self.store_effect_var(i, value));
        }
        out
    }

    // ---------- Easing ----------

    /// 進み具合 `~ea_t` を0から1に収めて求める。
    fn easing_t(&mut self, start: &SExpr, length: &SExpr) -> (SExpr, Vec<SStmt>) {
        let t = self.temp("ea_t", "~ea_t", true);
        let beat = self.clock_temp_pub(Clock::Beat);
        let raw = s_div(s_sub(beat, start.clone()), length.clone());
        let mut out = vec![self.set_temp_pub(&t, raw)];
        for (beyond, limit) in [(BinaryOp::Lt, 0.0), (BinaryOp::Gt, 1.0)] {
            out.push(SStmt::If {
                cond: binary(beyond, t.clone(), SExpr::Num(limit)),
                then: vec![self.set_temp_pub(&t, SExpr::Num(limit))],
                els: Vec::new(),
            });
        }
        (t, out)
    }

    fn easing_result(&mut self) -> SExpr {
        self.temp("ea_result", "~er", true)
    }

    /// Easing の共通定義を1度だけ作り、その呼び出しを返す。`options` は定数なら定義に埋め込む。
    fn call_easing(
        &mut self,
        kind: &str,
        args: [(&str, SExpr); 4],
        options: &[(&str, &SExpr)],
        body: impl FnOnce(&mut Self, &[SExpr; 4], &[SExpr]) -> Vec<SStmt>,
    ) -> SStmt {
        let mut key = format!("easing:{kind}");
        let mut params: Vec<String> = args.iter().map(|(name, _)| (*name).to_owned()).collect();
        let inner = [0, 1, 2, 3].map(|i| SExpr::Arg {
            name: params[i].clone(),
        });
        let mut call_args: Vec<SExpr> = args.into_iter().map(|(_, value)| value).collect();
        let mut inner_options = Vec::new();
        for (name, value) in options {
            if let Some(value) = value.const_val() {
                let value = value.to_number();
                key.push_str(&format!(":{value}"));
                inner_options.push(SExpr::Num(value));
            } else {
                key.push_str(":?");
                params.push((*name).to_owned());
                call_args.push((*value).clone());
                inner_options.push(SExpr::Arg {
                    name: (*name).to_owned(),
                });
            }
        }
        let def = match self.builtin_proc_defs.get(&key) {
            Some(def) => *def,
            None => {
                let body = body(self, &inner, &inner_options);
                let arg_ids = params.iter().map(|_| self.next_id()).collect();
                let def = self.extra_def_base + self.extra_defs.len();
                self.extra_defs.push(crate::ir::DefInfo {
                    proccode: format!(
                        "~e{}{}",
                        self.builtin_proc_defs.len(),
                        " %s".repeat(params.len())
                    ),
                    direct_params: params,
                    arg_ids,
                    warp: true,
                    body,
                });
                self.builtin_proc_defs.insert(key, def);
                def
            }
        };
        SStmt::Call {
            def,
            args: call_args,
        }
    }

    /// `base + delta * t^power`。円弧なら `t^power` の代わりに `sqrt(1 - t^power)`。
    fn easing_curve(
        &mut self,
        arc: bool,
        start: SExpr,
        length: SExpr,
        base: SExpr,
        delta: SExpr,
        power: &SExpr,
    ) -> SStmt {
        self.call_easing(
            if arc { "arc" } else { "power" },
            [("s", start), ("l", length), ("b", base), ("d", delta)],
            &[("p", power)],
            |g, [start, length, base, delta], options| {
                let (t, mut out) = g.easing_t(start, length);
                let mut e = s_pow(t, options[0].clone());
                if arc {
                    e = s_math(MathOp::Sqrt, s_sub(SExpr::Num(1.0), e));
                }
                let result = g.easing_result();
                out.push(g.set_temp_pub(&result, s_add(base.clone(), s_mul(delta.clone(), e))));
                out
            },
        )
    }

    /// 種類の決まった Easing の値を `~er` に求める文。InOut は前半と後半の2つになる。
    ///
    /// 終わりから逆に進めると Out は In に、CircOut は CircIn になるので、定義は増やさない。
    fn easing_parts(&mut self, name: &str, params: &EaseParams) -> Vec<SStmt> {
        let EaseParams {
            start,
            length,
            from,
            to,
            offset,
            power,
            speed,
        } = params;
        let start = if *offset == SExpr::Num(0.0) {
            start.clone()
        } else {
            s_add(start.clone(), offset.clone())
        };
        let up = s_sub(to.clone(), from.clone());
        let down = s_sub(from.clone(), to.clone());
        // 長さが0なら進み具合は0か1だけで、逆にたどると符号のない0で割ってしまう。
        let instant = length
            .const_val()
            .is_some_and(|length| length.to_number() == 0.0);
        let back = |length: &SExpr| s_mul(length.clone(), SExpr::Num(-1.0));
        let end = s_add(start.clone(), length.clone());
        match name {
            "In" => vec![self.easing_curve(false, start, length.clone(), from.clone(), up, power)],
            "CircIn" => {
                vec![self.easing_curve(true, start, length.clone(), to.clone(), down, power)]
            }
            "CircOut" if instant => {
                vec![self.easing_curve(true, start, length.clone(), to.clone(), down, power)]
            }
            "CircOut" => {
                vec![self.easing_curve(true, end, back(length), from.clone(), up, power)]
            }
            "InOut" if !instant => {
                let half_length = s_div(length.clone(), SExpr::Num(2.0));
                let half = s_div(up, SExpr::Num(2.0));
                let first = self.easing_curve(
                    false,
                    start,
                    half_length.clone(),
                    from.clone(),
                    half.clone(),
                    power,
                );
                let falling = s_mul(half.clone(), SExpr::Num(-1.0));
                let second =
                    self.easing_curve(false, end, back(&half_length), half, falling, power);
                vec![first, second]
            }
            "Elastic" => vec![self.call_easing(
                "elastic",
                [
                    ("s", start),
                    ("l", length.clone()),
                    ("b", to.clone()),
                    ("d", down),
                ],
                &[("p", power), ("v", speed)],
                |g, [start, length, base, delta], options| {
                    let (t, mut out) = g.easing_t(start, length);
                    let k = s_pow(s_sub(SExpr::Num(1.0), t), options[0].clone());
                    let p = g.temp("ea_p", "~ea_p", true);
                    let beat = g.clock_temp_pub(Clock::Beat);
                    let turn = s_mul(
                        s_mul(s_sub(beat, start.clone()), SExpr::Num(360.0)),
                        options[1].clone(),
                    );
                    out.push(g.set_temp_pub(&p, turn));
                    out.push(SStmt::If {
                        cond: s_lt(p.clone(), SExpr::Num(0.0)),
                        then: vec![g.set_temp_pub(&p, SExpr::Num(0.0))],
                        els: Vec::new(),
                    });
                    let result = g.easing_result();
                    let value = s_add(
                        s_mul(s_mul(s_math(MathOp::Cos, p), delta.clone()), k),
                        base.clone(),
                    );
                    out.push(g.set_temp_pub(&result, value));
                    out
                },
            )],
            _ if instant => {
                vec![self.easing_curve(false, start, length.clone(), from.clone(), up, power)]
            }
            _ => vec![self.easing_curve(false, end, back(length), to.clone(), down, power)],
        }
    }

    /// 2つに分けた結果を足し、1つの値にする。
    fn easing_total(&mut self, parts: Vec<SStmt>) -> (Vec<SStmt>, SExpr) {
        let result = self.easing_result();
        let mut parts = parts.into_iter();
        let mut out: Vec<SStmt> = parts.next().into_iter().collect();
        let Some(second) = parts.next() else {
            return (out, result);
        };
        let half = self.temp("ea_half", "~ea_half", true);
        out.push(self.set_temp_pub(&half, result.clone()));
        out.push(second);
        (out, s_add(half, result))
    }

    fn easing_named(
        &mut self,
        name: &str,
        target: &EaseTarget,
        how: Assign,
        params: &EaseParams,
        ctx: &Ctx,
    ) -> Vec<SStmt> {
        let parts = self.easing_parts(name, params);
        if matches!(how, Assign::Mul | Assign::Join) && parts.len() == 2 {
            // 掛け算では前半だけを掛け、後半は足す。
            let mut out = Vec::new();
            for (part, how) in parts.into_iter().zip([how, Assign::Add]) {
                out.push(part);
                let value = self.easing_result();
                out.extend(self.assign_place(ctx, &target.place, how, value, target.index.clone()));
            }
            return out;
        }
        let (mut out, value) = self.easing_total(parts);
        out.extend(self.assign_place(ctx, &target.place, how, value, target.index.clone()));
        out
    }

    fn gen_easing(
        &mut self,
        args: &[Expr],
        outputs: &[Output],
        ctx: &Ctx,
        track: &mut Track,
    ) -> Vec<SStmt> {
        let Some(output) = outputs.first() else {
            return Vec::new();
        };
        let kind_const = crate::generate::const_eval(&args[0]).map(|v| v.to_scratch_string());
        let kind_owned = kind_const.clone();
        let params = EaseParams {
            start: self.lower_ez(&args[1], ctx),
            length: self.lower_ez(&args[2], ctx),
            from: self.lower_ez(&args[3], ctx),
            to: self.lower_ez(&args[4], ctx),
            offset: self.lower_ez(&args[5], ctx),
            power: self.lower_ez(&args[6], ctx),
            speed: self.lower_ez(&args[7], ctx),
        };
        let target = EaseTarget {
            place: output.to.clone(),
            index: None,
        };
        let how = output.how;
        if let Some(name) = kind_owned.as_deref() {
            return self.easing_named_dispatch(&target, how, Some(name), &params, ctx, track);
        }
        let kind_s = self.lower_ez(&args[0], ctx);
        self.easing_dynamic(&target, how, &kind_s, &params, ctx, track)
    }

    fn easing_named_dispatch(
        &mut self,
        target: &EaseTarget,
        how: Assign,
        kind_const: Option<&str>,
        params: &EaseParams,
        ctx: &Ctx,
        _track: &mut Track,
    ) -> Vec<SStmt> {
        const KINDS: [&str; 6] = ["In", "Out", "InOut", "CircIn", "CircOut", "Elastic"];
        match kind_const {
            Some(name) if KINDS.contains(&name) => {
                self.easing_named(name, target, how, params, ctx)
            }
            Some(other) => {
                self.warn(format!("Unknown Easing kind: {other}"));
                self.easing_named("Out", target, how, params, ctx)
            }
            None => self.easing_named("Out", target, how, params, ctx),
        }
    }

    fn easing_dynamic(
        &mut self,
        target: &EaseTarget,
        how: Assign,
        kind_s: &SExpr,
        params: &EaseParams,
        ctx: &Ctx,
        _track: &mut Track,
    ) -> Vec<SStmt> {
        if let Some(kind) = kind_s.const_val() {
            return self.easing_named(&kind.to_scratch_string(), target, how, params, ctx);
        }
        if matches!(how, Assign::Mul | Assign::Join) {
            return Self::easing_by_kind(kind_s, |name| {
                self.easing_named(name, target, how, params, ctx)
            });
        }
        let start = s_add(params.start.clone(), params.offset.clone());
        let mut out = vec![self.call_easing(
            "any",
            [
                ("s", start),
                ("l", params.length.clone()),
                ("b", params.from.clone()),
                ("e", params.to.clone()),
            ],
            &[("p", &params.power), ("v", &params.speed), ("k", kind_s)],
            |g, [start, length, from, to], options| {
                let params = EaseParams {
                    start: start.clone(),
                    length: length.clone(),
                    from: from.clone(),
                    to: to.clone(),
                    offset: SExpr::Num(0.0),
                    power: options[0].clone(),
                    speed: options[1].clone(),
                };
                Self::easing_by_kind(&options[2], |name| {
                    let parts = g.easing_parts(name, &params);
                    let single = parts.len() == 1;
                    let (mut out, value) = g.easing_total(parts);
                    if !single {
                        let result = g.easing_result();
                        out.push(g.set_temp_pub(&result, value));
                    }
                    out
                })
            },
        )];
        let value = self.easing_result();
        out.extend(self.assign_place(ctx, &target.place, how, value, target.index.clone()));
        out
    }

    /// 実行時の種類で分ける。知らない種類は Out にする。
    fn easing_by_kind(kind: &SExpr, mut make: impl FnMut(&str) -> Vec<SStmt>) -> Vec<SStmt> {
        let mut current = make("Out");
        for name in ["In", "InOut", "CircIn", "CircOut", "Elastic"] {
            current = vec![SStmt::If {
                cond: s_eq(kind.clone(), SExpr::Text(name.to_owned())),
                then: make(name),
                els: current,
            }];
        }
        current
    }

    // ---------- Batch Easing ----------

    fn offset_for_order(
        &self,
        order: &str,
        n: SExpr,
        count: SExpr,
        offset: &SExpr,
        step: &SExpr,
        offset_power: &SExpr,
    ) -> SExpr {
        match order {
            "backward" => s_add(
                offset.clone(),
                s_mul(s_sub(s_sub(count, SExpr::Num(1.0)), n), step.clone()),
            ),
            "curve_in" => {
                let frac = s_div(n, s_sub(count, SExpr::Num(1.0)));
                s_add(
                    offset.clone(),
                    s_mul(
                        s_pow(frac, offset_power.clone()),
                        s_sub(step.clone(), offset.clone()),
                    ),
                )
            }
            "curve_out" => {
                let frac = s_div(n, s_sub(count, SExpr::Num(1.0)));
                let term = s_sub(
                    SExpr::Num(1.0),
                    s_pow(s_sub(SExpr::Num(1.0), frac), offset_power.clone()),
                );
                s_add(
                    offset.clone(),
                    s_mul(term, s_sub(step.clone(), offset.clone())),
                )
            }
            _ => s_add(offset.clone(), s_mul(n, step.clone())),
        }
    }

    fn gen_batch(
        &mut self,
        args: &[Expr],
        outputs: &[Output],
        ctx: &Ctx,
        track: &mut Track,
    ) -> Vec<SStmt> {
        let Some(output) = outputs.first() else {
            return Vec::new();
        };
        let place = output.to.clone();
        let how = output.how;
        let kind_const = crate::generate::const_eval(&args[1]).map(|v| v.to_scratch_string());
        let order_const = crate::generate::const_eval(&args[10]).map(|v| v.to_scratch_string());
        let count_s = self.lower_ez(&args[0], ctx);
        let base_params = EaseParams {
            start: self.lower_ez(&args[2], ctx),
            length: self.lower_ez(&args[3], ctx),
            from: self.lower_ez(&args[4], ctx),
            to: self.lower_ez(&args[5], ctx),
            offset: self.lower_ez(&args[6], ctx),
            power: self.lower_ez(&args[8], ctx),
            speed: self.lower_ez(&args[9], ctx),
        };
        let step_s = self.lower_ez(&args[7], ctx);
        let offset_power_s = self.lower_ez(&args[11], ctx);
        let offset_s = base_params.offset.clone();

        let resolved = self.resolve_place_pub(ctx, &place);
        let is_list = resolved_is_list(&resolved);
        let is_expanded = self.plans_is_expanded_pub(&place.var);
        let orders: Vec<&str> = match order_const.as_deref() {
            Some(o) if ["forward", "backward", "curve_in", "curve_out"].contains(&o) => vec![],
            Some(other) => {
                self.warn(format!("Unknown Batch Easing order: {other}"));
                vec![]
            }
            None => vec!["forward", "backward", "curve_in", "curve_out"],
        };
        let _ = orders;

        if is_expanded {
            let count_const = match crate::generate::const_eval(&args[0]) {
                Some(v) => v.to_number(),
                None => {
                    self.error(
                        "When an array uses per-element variables, the Batch Easing count must be constant",
                    );
                    return Vec::new();
                }
            };
            let total = if count_const > 0.0 {
                count_const.floor() as usize
            } else {
                0
            };
            let first_idx = match &place.index {
                None => 1.0,
                Some(idx) => crate::generate::const_eval(idx)
                    .map(|v| v.to_number())
                    .unwrap_or(1.0),
            };
            let mut out = Vec::new();
            for n in 0..total {
                let target = EaseTarget {
                    place: Place {
                        var: place.var.clone(),
                        index: Some(Box::new(Expr::Num {
                            value: first_idx + n as f64,
                        })),
                    },
                    index: None,
                };
                match order_const.as_deref() {
                    Some(order)
                        if ["forward", "backward", "curve_in", "curve_out"].contains(&order) =>
                    {
                        let params = EaseParams {
                            offset: self.offset_for_order(
                                order,
                                SExpr::Num(n as f64),
                                SExpr::Num(count_const),
                                &offset_s,
                                &step_s,
                                &offset_power_s,
                            ),
                            ..base_params.clone()
                        };
                        let kind_s = self.lower_ez(&args[1], ctx);
                        let mut part = if let Some(k) = kind_const.as_deref() {
                            self.easing_named_dispatch(&target, how, Some(k), &params, ctx, track)
                        } else {
                            self.easing_dynamic(&target, how, &kind_s, &params, ctx, track)
                        };
                        out.append(&mut part);
                    }
                    _ => {
                        // 順番は実行時に決まる。
                        let entry = track.clone();
                        let mut branches: Vec<(String, Vec<SStmt>)> = Vec::new();
                        let mut end_tracks: Vec<Track> = Vec::new();
                        for order in ["forward", "backward", "curve_in", "curve_out"] {
                            let params = EaseParams {
                                offset: self.offset_for_order(
                                    order,
                                    SExpr::Num(n as f64),
                                    SExpr::Num(count_const),
                                    &offset_s,
                                    &step_s,
                                    &offset_power_s,
                                ),
                                ..base_params.clone()
                            };
                            let mut t = entry.clone();
                            let branch = if let Some(k) = kind_const.as_deref() {
                                self.easing_named_dispatch(
                                    &target,
                                    how,
                                    Some(k),
                                    &params,
                                    ctx,
                                    &mut t,
                                )
                            } else {
                                let kind_s = self.lower_ez(&args[1], ctx);
                                self.easing_dynamic(&target, how, &kind_s, &params, ctx, &mut t)
                            };
                            branches.push((order.to_owned(), branch));
                            end_tracks.push(t);
                        }
                        let order_s = self.lower_ez(&args[10], ctx);
                        let mut current: Vec<SStmt> =
                            branches.last().map(|(_, b)| b.clone()).unwrap_or_default();
                        for (order_name, branch) in branches.iter().rev().skip(1) {
                            current = vec![SStmt::If {
                                cond: s_eq(order_s.clone(), SExpr::Text(order_name.clone())),
                                then: branch.clone(),
                                els: current,
                            }];
                        }
                        let mut merged = end_tracks[0].clone();
                        for t in end_tracks.iter().skip(1) {
                            merged = Track::merge(&merged, t);
                        }
                        *track = merged;
                        out.push(SStmt::If {
                            cond: s_eq(order_s, SExpr::Text(branches[0].0.clone())),
                            then: branches[0].1.clone(),
                            els: current,
                        });
                    }
                }
            }
            return out;
        }

        if is_list {
            let (list_id, list_name) = match resolved {
                ResolvedKind::List { id, name } => (id, name),
                _ => return Vec::new(),
            };
            let make_loop =
                |g: &mut Gen<'a>, order: &str, ctx: &Ctx, track: &mut Track| -> Vec<SStmt> {
                    g.batch_loop(
                        order,
                        &place,
                        how,
                        &list_id,
                        &list_name,
                        &count_s,
                        &base_params,
                        &step_s,
                        &offset_power_s,
                        &offset_s,
                        kind_const.as_deref(),
                        args,
                        ctx,
                        track,
                    )
                };
            return match order_const.as_deref() {
                Some(order)
                    if ["forward", "backward", "curve_in", "curve_out"].contains(&order) =>
                {
                    make_loop(self, order, ctx, track)
                }
                Some(other) => {
                    self.warn(format!("Unknown Batch Easing order: {other}"));
                    make_loop(self, "forward", ctx, track)
                }
                None => {
                    let order_s = self.lower_ez(&args[10], ctx);
                    let entry = track.clone();
                    let mut branches: Vec<(String, Vec<SStmt>)> = Vec::new();
                    let mut end_tracks: Vec<Track> = Vec::new();
                    for order in ["forward", "backward", "curve_in", "curve_out"] {
                        let mut t = entry.clone();
                        let branch = make_loop(self, order, ctx, &mut t);
                        branches.push((order.to_owned(), branch));
                        end_tracks.push(t);
                    }
                    let mut merged = end_tracks[0].clone();
                    for t in end_tracks.iter().skip(1) {
                        merged = Track::merge(&merged, t);
                    }
                    *track = merged;
                    let mut current = branches.last().map(|(_, b)| b.clone()).unwrap_or_default();
                    for (order_name, branch) in branches.iter().rev().skip(1) {
                        current = vec![SStmt::If {
                            cond: s_eq(order_s.clone(), SExpr::Text(order_name.clone())),
                            then: branch.clone(),
                            els: current,
                        }];
                    }
                    vec![SStmt::If {
                        cond: s_eq(order_s, SExpr::Text(branches[0].0.clone())),
                        then: branches[0].1.clone(),
                        els: current,
                    }]
                }
            };
        }

        // 1つの値を出力先にする場合は個数が1のときだけ書く。
        let count_const = crate::generate::const_eval(&args[0]).map(|v| v.to_number());
        if count_const == Some(1.0) {
            let order = order_const.as_deref().unwrap_or("forward");
            let params = EaseParams {
                offset: self.offset_for_order(
                    order,
                    SExpr::Num(0.0),
                    SExpr::Num(1.0),
                    &offset_s,
                    &step_s,
                    &offset_power_s,
                ),
                ..base_params.clone()
            };
            let target = EaseTarget {
                place: place.clone(),
                index: None,
            };
            if let Some(k) = kind_const.as_deref() {
                return self.easing_named_dispatch(&target, how, Some(k), &params, ctx, track);
            }
            let kind_s = self.lower_ez(&args[1], ctx);
            return self.easing_dynamic(&target, how, &kind_s, &params, ctx, track);
        }
        self.error("The Batch Easing output must be an array or a list");
        Vec::new()
    }

    #[allow(clippy::too_many_arguments)]
    fn batch_loop(
        &mut self,
        order: &str,
        place: &Place,
        how: Assign,
        list_id: &str,
        list_name: &str,
        count_s: &SExpr,
        base_params: &EaseParams,
        step_s: &SExpr,
        offset_power_s: &SExpr,
        offset_s: &SExpr,
        kind_const: Option<&str>,
        args: &[Expr],
        ctx: &Ctx,
        track: &mut Track,
    ) -> Vec<SStmt> {
        let i_var = self.temp("ba_i", "~ba_i", true);
        let first_var = self.temp("ba_first", "~ba_first", true);
        let count_var = self.temp("ba_count", "~ba_count", true);
        let _ = args;
        let first_s = match &place.index {
            None => SExpr::Num(1.0),
            Some(idx) => self.lower_ez(idx, ctx),
        };
        let mut out = vec![
            self.set_temp_pub(&i_var, SExpr::Num(0.0)),
            self.set_temp_pub(&first_var, first_s),
            self.set_temp_pub(&count_var, count_s.clone()),
        ];
        if !self.fixed_lists.contains(&place.var) {
            out.push(SStmt::RepeatUntil {
                cond: s_not(s_lt(
                    SExpr::ListLen {
                        id: list_id.to_owned(),
                        name: list_name.to_owned(),
                    },
                    s_add(first_var.clone(), count_var.clone()),
                )),
                body: vec![SStmt::AddToList {
                    id: list_id.to_owned(),
                    name: list_name.to_owned(),
                    item: SExpr::Text(String::new()),
                }],
            });
        }
        let offset_n = self.offset_for_order(
            order,
            i_var.clone(),
            count_var.clone(),
            offset_s,
            step_s,
            offset_power_s,
        );
        let params = EaseParams {
            offset: offset_n,
            ..base_params.clone()
        };
        let target = EaseTarget {
            place: place.clone(),
            index: Some(s_add(first_var.clone(), i_var.clone())),
        };
        let body_stmts = if let Some(k) = kind_const {
            self.easing_named_dispatch(&target, how, Some(k), &params, ctx, track)
        } else {
            // args[1] は種類の式。再度下げる。
            let kind_s = self.lower_ez(&args[1], ctx);
            self.easing_dynamic(&target, how, &kind_s, &params, ctx, track)
        };
        let mut body = body_stmts;
        body.push(self.set_temp_pub(&i_var, s_add(i_var.clone(), SExpr::Num(1.0))));
        out.push(SStmt::Repeat {
            times: count_var,
            body,
        });
        out
    }

    // ---------- HSVA ----------

    fn const_hsva_number(expr: &SExpr) -> Option<f64> {
        expr.const_val().map(|value| value.to_number())
    }

    /// 定数の HSVA を、状態を持つ v167 が影響しない場合だけ計算する。
    /// 戻り値は color、1回目の brightness、2回目の brightness、1回目の ghost、2回目の ghost、次に残す v167。
    fn const_hsva_effects(&self, hp: &HsvaParams, no_hue: &FlagSpec) -> Option<[f64; 6]> {
        let h = Self::const_hsva_number(&hp.h)?;
        let s = Self::const_hsva_number(&hp.s)?;
        let v = Self::const_hsva_number(&hp.v)?;
        let a = Self::const_hsva_number(&hp.a)?;
        let hue_term = match no_hue.konst {
            Some(true) => 0.0,
            Some(false) => self.camera_var_pub("hue").const_val()?.to_number(),
            None => return None,
        };

        let hdeg = (h + hue_term) * 3.6;
        let s1 = s * 0.01;
        let v1 = v * 0.01;
        let c = s1 * v1;
        let xch = c * (1.0 - (scratch_mod(hdeg * 0.016666, 2.0) - 1.0).abs());
        let m = v1 - c;
        let sector = (hdeg * 0.016666).floor();
        let channel = |offset: f64| {
            let idx = scratch_mod(sector + offset, 6.0);
            let term = if idx == 0.0 || idx == 5.0 {
                c
            } else if idx == 1.0 || idx == 4.0 {
                xch
            } else {
                0.0
            };
            255.0 * (m + term)
        };
        let r = channel(0.0);
        let g = channel(4.0);
        let b = channel(2.0);
        let alpha = (100.0 - a) * 0.01;

        let v163;
        let v164;
        let v165;
        let v166;
        let v167;
        let mut v167_assigned = true;
        if r < g || r < b {
            if g < r || g < b {
                v163 = b;
                v166 = 133.3333;
                if r > g {
                    v164 = r;
                    v165 = g;
                    v167 = 33.3333;
                } else {
                    v164 = g;
                    v165 = r;
                    v167 = -33.3333;
                }
            } else {
                v163 = g;
                v166 = 66.6666;
                if r > b {
                    v164 = r;
                    v165 = b;
                    v167 = -33.3333;
                } else {
                    v164 = b;
                    v165 = r;
                    v167 = 33.3333;
                }
            }
        } else {
            v163 = r;
            if g > b {
                v166 = 0.0;
                v164 = g;
                v165 = b;
                v167 = 33.3333;
            } else {
                v166 = 200.0;
                v164 = b;
                v165 = g;
                v167 = 0.0;
                v167_assigned = false;
            }
        }
        if !v167_assigned {
            return None;
        }

        let (v169, v170, mut v172, v168);
        if v163 < 128.0 {
            v170 = 100.0;
            let raw = 255.0 * (v163 - v165) / (255.0 - v165);
            v168 =
                v166 + v167 * (((255.0 * (v164 - v165)) / (255.0 - v165) + (255.0 - raw)) / 255.0);
            v169 = 0.39215686274509803 * raw - 100.0;
            v172 = 100.0 - 0.39215686274509803 * v165;
        } else {
            v170 = -100.0;
            v169 = 100.0 * (v165 / v163);
            v168 = v166 + v167 * ((v164 - v165) / v163);
            v172 = 0.39215686274509803 * v163;
        }
        let mut v171;
        if alpha >= 1.0 || alpha.is_nan() {
            v171 = 0.0;
        } else if alpha > 0.0 {
            v171 = 100.0 - 100.0 * ((alpha * v172) / (100.0 - alpha * (100.0 - v172)));
            v172 = 100.0 - alpha * (100.0 - v172);
        } else {
            v171 = 100.0;
            v172 = 100.0;
        }
        if v172.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            v171 = 100.0;
        }
        Some([v168, v169, v170, v171, v172, v167])
    }

    fn hsva_proc_key(no_cam: &FlagSpec, no_hue: &FlagSpec, fisheye_input: bool) -> String {
        fn flag_bit(value: Option<bool>) -> char {
            match value {
                Some(true) => 't',
                Some(false) => 'f',
                None => 'd',
            }
        }
        format!(
            "{}{}{}",
            flag_bit(no_cam.konst),
            flag_bit(no_hue.konst),
            if fisheye_input { 'f' } else { '0' }
        )
    }

    fn hsva_proc_def(
        &mut self,
        key: &str,
        no_cam: &FlagSpec,
        no_hue: &FlagSpec,
        fisheye_input: bool,
    ) -> usize {
        if let Some(def) = self.hsva_proc_defs.get(key) {
            return *def;
        }
        let serial = self.hsva_proc_defs.len();
        let def_pos = self.extra_defs.len();
        let def_index = self.extra_def_base + def_pos;
        self.hsva_proc_defs.insert(key.to_owned(), def_index);

        let mut names: Vec<&str> = vec!["x", "y", "d", "z", "c", "h", "s", "v", "a"];
        if fisheye_input {
            names.push("fe");
        }
        if no_hue.konst.is_none() {
            names.push("nh");
        }
        if no_cam.konst.is_none() {
            names.push("nc");
        }
        let placeholders = " %s".repeat(names.len());
        let proccode = format!("~h{serial}{placeholders}");
        let arg_ids = (0..names.len()).map(|_| self.next_id()).collect::<Vec<_>>();
        self.extra_defs.push(crate::ir::DefInfo {
            proccode,
            direct_params: names.iter().map(|name| (*name).to_owned()).collect(),
            arg_ids,
            warp: true,
            body: Vec::new(),
        });

        let arg = |name: &str| SExpr::Arg {
            name: name.to_owned(),
        };
        let hp = HsvaParams {
            h: arg("h"),
            s: arg("s"),
            v: arg("v"),
            a: arg("a"),
        };
        let cam_spec = match no_cam.konst {
            Some(value) => FlagSpec::konst(value),
            None => FlagSpec {
                expr: arg("nc"),
                konst: None,
            },
        };
        let hue_spec = match no_hue.konst {
            Some(value) => FlagSpec::konst(value),
            None => FlagSpec {
                expr: arg("nh"),
                konst: None,
            },
        };
        let fisheye = if fisheye_input { Some(arg("fe")) } else { None };
        let ctx = Ctx {
            func: None,
            in_loop: 0,
            proc_args: false,
        };
        let mut proc_track = Track::unknown();
        let body = self.hsva_stamp_inline(
            &ctx,
            &mut proc_track,
            (arg("x"), arg("y"), arg("d"), arg("z")),
            arg("c"),
            &hp,
            &cam_spec,
            &hue_spec,
            fisheye,
        );
        self.extra_defs[def_pos].body = body;
        def_index
    }

    /// 定数に畳めた HSVA の2枚重ね。座標以外の計算は生成時に終わっている。
    #[allow(clippy::too_many_arguments)]
    fn hsva_const_pair(
        &mut self,
        ctx: &Ctx,
        track: &mut Track,
        coords: (SExpr, SExpr, SExpr, SExpr),
        costume: SExpr,
        effects: [f64; 6],
        fisheye_override: Option<SExpr>,
    ) -> Vec<SStmt> {
        let overrides1 = EffectOverride {
            brightness: Some(SExpr::Num(effects[1])),
            ghost: Some(SExpr::Num(effects[3])),
            fisheye: fisheye_override,
            ..EffectOverride::default()
        };
        let mut out = self.stamp_once(
            ctx,
            track,
            coords.0,
            coords.1,
            coords.2,
            coords.3,
            costume,
            Some(SExpr::Num(effects[0])),
            &overrides1,
        );
        out.push(SStmt::SetEffect {
            effect: EFF_NAMES[EFF_BRIGHT],
            value: SExpr::Num(effects[2]),
        });
        out.push(SStmt::SetEffect {
            effect: EFF_NAMES[EFF_GHOST],
            value: SExpr::Num(effects[4]),
        });
        out.push(SStmt::Stamp);
        track.overwritten(EFF_BRIGHT..EFF_GHOST + 1);
        track.emitted[EFF_BRIGHT] = Some(effects[2]);
        track.emitted[EFF_GHOST] = Some(effects[4]);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn hsva_const_stamp(
        &mut self,
        ctx: &Ctx,
        track: &mut Track,
        raw: (SExpr, SExpr, SExpr, SExpr),
        costume: SExpr,
        no_cam: &FlagSpec,
        effects: [f64; 6],
        fisheye_override: Option<SExpr>,
    ) -> Vec<SStmt> {
        let hv167 = self.temp("hv_167", "~hv167", true);
        let mut out = vec![self.set_temp_pub(&hv167, SExpr::Num(effects[5]))];
        match no_cam.konst {
            Some(true) => out.extend(self.hsva_const_pair(
                ctx,
                track,
                raw,
                costume,
                effects,
                fisheye_override,
            )),
            Some(false) => {
                let transformed = self.camera_transform(raw.0, raw.1, raw.2, raw.3);
                out.extend(self.hsva_const_pair(
                    ctx,
                    track,
                    transformed,
                    costume,
                    effects,
                    fisheye_override,
                ));
            }
            None => {
                let x = self.temp("hsva_cam_x", "~hvcx", true);
                let y = self.temp("hsva_cam_y", "~hvcy", true);
                let d = self.temp("hsva_cam_d", "~hvcd", true);
                let z = self.temp("hsva_cam_z", "~hvcz", true);
                out.extend(vec![
                    self.set_temp_pub(&x, raw.0.clone()),
                    self.set_temp_pub(&y, raw.1.clone()),
                    self.set_temp_pub(&d, raw.2.clone()),
                    self.set_temp_pub(&z, raw.3.clone()),
                ]);
                let transformed = self.camera_transform(raw.0, raw.1, raw.2, raw.3);
                out.push(SStmt::If {
                    cond: no_cam.expr.clone(),
                    then: Vec::new(),
                    els: vec![
                        self.set_temp_pub(&x, transformed.0),
                        self.set_temp_pub(&y, transformed.1),
                        self.set_temp_pub(&d, transformed.2),
                        self.set_temp_pub(&z, transformed.3),
                    ],
                });
                out.extend(self.hsva_const_pair(
                    ctx,
                    track,
                    (x, y, d, z),
                    costume,
                    effects,
                    fisheye_override,
                ));
            }
        }
        out
    }

    /// HSVA の計算は大きいので共有の手続きへ出す。効果が読めないときは、残す効果を手続きの外でそろえる。
    #[allow(clippy::too_many_arguments)]
    fn hsva_stamp(
        &mut self,
        ctx: &Ctx,
        track: &mut Track,
        raw: (SExpr, SExpr, SExpr, SExpr),
        costume: SExpr,
        hp: &HsvaParams,
        no_cam: &FlagSpec,
        no_hue: &FlagSpec,
        fisheye_override: Option<SExpr>,
    ) -> Vec<SStmt> {
        if hp
            .a
            .const_val()
            .is_some_and(|value| value.to_number() >= 100.0)
        {
            return Vec::new();
        }
        if let Some(effects) = self.const_hsva_effects(hp, no_hue) {
            return self.hsva_const_stamp(
                ctx,
                track,
                raw,
                costume,
                no_cam,
                effects,
                fisheye_override,
            );
        }
        let fisheye_zero = matches!(
            fisheye_override.as_ref().and_then(SExpr::const_val),
            Some(ConstVal::Num(n)) if n == 0.0
        );
        let fisheye_input = fisheye_override.is_some() && !fisheye_zero;
        let key = Self::hsva_proc_key(no_cam, no_hue, fisheye_input);
        let def = self.hsva_proc_def(&key, no_cam, no_hue, fisheye_input);
        let mut args = vec![
            raw.0,
            raw.1,
            raw.2,
            raw.3,
            costume,
            hp.h.clone(),
            hp.s.clone(),
            hp.v.clone(),
            hp.a.clone(),
        ];
        if fisheye_input {
            args.push(fisheye_override.expect("fisheye is missing"));
        }
        if no_hue.konst.is_none() {
            args.push(no_hue.expr.clone());
        }
        if no_cam.konst.is_none() {
            args.push(no_cam.expr.clone());
        }
        let indices: &[usize] = if fisheye_input {
            &[4, 5, 6]
        } else {
            &[3, 4, 5, 6]
        };
        let mut out = self.effect_catchup_only(ctx, track, indices);
        out.push(SStmt::Call { def, args });
        track.overwritten(0..if fisheye_input { 4 } else { 3 });
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn hsva_stamp_inline(
        &mut self,
        ctx: &Ctx,
        track: &mut Track,
        raw: (SExpr, SExpr, SExpr, SExpr),
        costume: SExpr,
        hp: &HsvaParams,
        no_cam: &FlagSpec,
        no_hue: &FlagSpec,
        fisheye_override: Option<SExpr>,
    ) -> Vec<SStmt> {
        match no_cam.konst {
            Some(true) => self.hsva_once(ctx, track, raw, costume, hp, no_hue, fisheye_override),
            Some(false) => {
                let transformed = self.camera_transform(raw.0, raw.1, raw.2, raw.3);
                self.hsva_once(
                    ctx,
                    track,
                    transformed,
                    costume,
                    hp,
                    no_hue,
                    fisheye_override,
                )
            }
            None => {
                // 本体を二重に作らず、座標だけを分ける。変換は式の計算だけなので、
                // 先に入れても絵は変わらない。
                let x = self.temp("hsva_cam_x", "~hvcx", true);
                let y = self.temp("hsva_cam_y", "~hvcy", true);
                let d = self.temp("hsva_cam_d", "~hvcd", true);
                let z = self.temp("hsva_cam_z", "~hvcz", true);
                let mut out = vec![
                    self.set_temp_pub(&x, raw.0.clone()),
                    self.set_temp_pub(&y, raw.1.clone()),
                    self.set_temp_pub(&d, raw.2.clone()),
                    self.set_temp_pub(&z, raw.3.clone()),
                ];
                let transformed = self.camera_transform(raw.0, raw.1, raw.2, raw.3);
                out.push(SStmt::If {
                    cond: no_cam.expr.clone(),
                    then: Vec::new(),
                    els: vec![
                        self.set_temp_pub(&x, transformed.0),
                        self.set_temp_pub(&y, transformed.1),
                        self.set_temp_pub(&d, transformed.2),
                        self.set_temp_pub(&z, transformed.3),
                    ],
                });
                out.extend(self.hsva_once(
                    ctx,
                    track,
                    (x, y, d, z),
                    costume,
                    hp,
                    no_hue,
                    fisheye_override,
                ));
                out
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn hsva_once(
        &mut self,
        ctx: &Ctx,
        track: &mut Track,
        coords: (SExpr, SExpr, SExpr, SExpr),
        costume: SExpr,
        hp: &HsvaParams,
        no_hue: &FlagSpec,
        fisheye_override: Option<SExpr>,
    ) -> Vec<SStmt> {
        let hv_h = self.temp("hv_h", "~hv_h", true);
        let hv_s = self.temp("hv_s", "~hv_s", true);
        let hv_v = self.temp("hv_v", "~hv_v", true);
        let hv_c = self.temp("hv_c", "~hv_c", true);
        let hv_x = self.temp("hv_x", "~hv_x", true);
        let hv_m = self.temp("hv_m", "~hv_m", true);
        let hv_sec = self.temp("hv_sec", "~hv_sec", true);
        let hv_r = self.temp("hv_r", "~hv_r", true);
        let hv_g = self.temp("hv_g", "~hv_g", true);
        let hv_b = self.temp("hv_b", "~hv_b", true);
        let hv_alpha = self.temp("hv_alpha", "~hv_alpha", true);
        let hv_hstep = self.temp("hv_hstep", "~hv_hstep", true);
        let hv_aden = self.temp("hv_aden", "~hv_aden", true);
        let hv_idx = self.temp("hv_idx", "~hv_idx", true);
        let hv_term = self.temp("hv_term", "~hv_term", true);
        let v163 = self.temp("hv_163", "~hv163", true);
        let v164 = self.temp("hv_164", "~hv164", true);
        let v165 = self.temp("hv_165", "~hv165", true);
        let v166 = self.temp("hv_166", "~hv166", true);
        let v167 = self.temp("hv_167", "~hv167", true);
        let v168 = self.temp("hv_168", "~hv168", true);
        let v169 = self.temp("hv_169", "~hv169", true);
        let v170 = self.temp("hv_170", "~hv170", true);
        let v171 = self.temp("hv_171", "~hv171", true);
        let v172 = self.temp("hv_172", "~hv172", true);
        let vraw = self.temp("hv_raw", "~hvraw", true);

        let hue = self.camera_var_pub("hue");
        let hue_term = match no_hue.konst {
            Some(true) => SExpr::Num(0.0),
            Some(false) => hue,
            None => s_mul(hue, s_sub(SExpr::Num(1.0), no_hue.expr.clone())),
        };

        let mut out: Vec<SStmt> =
            vec![self.set_temp_pub(&hv_h, s_mul(s_add(hp.h.clone(), hue_term), SExpr::Num(3.6)))];
        out.push(self.set_temp_pub(&hv_s, s_mul(hp.s.clone(), SExpr::Num(0.01))));
        out.push(self.set_temp_pub(&hv_v, s_mul(hp.v.clone(), SExpr::Num(0.01))));
        out.push(self.set_temp_pub(&hv_c, s_mul(hv_s.clone(), hv_v.clone())));
        out.push(self.set_temp_pub(&hv_hstep, s_mul(hv_h.clone(), SExpr::Num(0.016666))));
        let x_expr = s_mul(
            hv_c.clone(),
            s_sub(
                SExpr::Num(1.0),
                s_math(
                    MathOp::Abs,
                    s_sub(s_mod(hv_hstep.clone(), SExpr::Num(2.0)), SExpr::Num(1.0)),
                ),
            ),
        );
        out.push(self.set_temp_pub(&hv_x, x_expr));
        out.push(self.set_temp_pub(&hv_m, s_sub(hv_v.clone(), hv_c.clone())));
        out.push(self.set_temp_pub(&hv_sec, s_math(MathOp::Floor, hv_hstep.clone())));
        // R, G, B。元の Alt の式と同じ向きにする。
        for (offset, channel) in [
            (0.0, hv_r.clone()),
            (4.0, hv_g.clone()),
            (2.0, hv_b.clone()),
        ] {
            out.push(self.set_temp_pub(
                &hv_idx,
                s_mod(s_add(hv_sec.clone(), SExpr::Num(offset)), SExpr::Num(6.0)),
            ));
            let term_if = self.channel_term_if(&hv_idx, &hv_c, &hv_x);
            out.push(term_if);
            out.push(self.set_temp_pub(
                &channel,
                s_mul(SExpr::Num(255.0), s_add(hv_m.clone(), hv_term.clone())),
            ));
        }
        out.push(self.set_temp_pub(
            &hv_alpha,
            s_mul(s_sub(SExpr::Num(100.0), hp.a.clone()), SExpr::Num(0.01)),
        ));

        // 並べ替え。元の HSVA Queue と同じ条件で分ける。
        let sort_if = SStmt::If {
            cond: s_or(
                s_lt(hv_r.clone(), hv_g.clone()),
                s_lt(hv_r.clone(), hv_b.clone()),
            ),
            then: vec![SStmt::If {
                cond: s_or(
                    s_lt(hv_g.clone(), hv_r.clone()),
                    s_lt(hv_g.clone(), hv_b.clone()),
                ),
                then: vec![
                    self.set_temp_pub(&v163, hv_b.clone()),
                    self.set_temp_pub(&v166, SExpr::Num(133.3333)),
                    SStmt::If {
                        cond: s_gt(hv_r.clone(), hv_g.clone()),
                        then: vec![
                            self.set_temp_pub(&v164, hv_r.clone()),
                            self.set_temp_pub(&v165, hv_g.clone()),
                            self.set_temp_pub(&v167, SExpr::Num(33.3333)),
                        ],
                        els: vec![
                            self.set_temp_pub(&v164, hv_g.clone()),
                            self.set_temp_pub(&v165, hv_r.clone()),
                            self.set_temp_pub(&v167, SExpr::Num(-33.3333)),
                        ],
                    },
                ],
                els: vec![
                    self.set_temp_pub(&v163, hv_g.clone()),
                    self.set_temp_pub(&v166, SExpr::Num(66.6666)),
                    SStmt::If {
                        cond: s_gt(hv_r.clone(), hv_b.clone()),
                        then: vec![
                            self.set_temp_pub(&v164, hv_r.clone()),
                            self.set_temp_pub(&v165, hv_b.clone()),
                            self.set_temp_pub(&v167, SExpr::Num(-33.3333)),
                        ],
                        els: vec![
                            self.set_temp_pub(&v164, hv_b.clone()),
                            self.set_temp_pub(&v165, hv_r.clone()),
                            self.set_temp_pub(&v167, SExpr::Num(33.3333)),
                        ],
                    },
                ],
            }],
            els: vec![
                self.set_temp_pub(&v163, hv_r.clone()),
                SStmt::If {
                    cond: s_gt(hv_g.clone(), hv_b.clone()),
                    then: vec![
                        self.set_temp_pub(&v166, SExpr::Num(0.0)),
                        self.set_temp_pub(&v164, hv_g.clone()),
                        self.set_temp_pub(&v165, hv_b.clone()),
                        self.set_temp_pub(&v167, SExpr::Num(33.3333)),
                    ],
                    els: vec![
                        self.set_temp_pub(&v166, SExpr::Num(200.0)),
                        self.set_temp_pub(&v164, hv_b.clone()),
                        self.set_temp_pub(&v165, hv_g.clone()),
                    ],
                },
            ],
        };
        out.push(sort_if);

        let const_factor = 0.39215686274509803;
        out.push(SStmt::If {
            cond: s_lt(v163.clone(), SExpr::Num(128.0)),
            then: vec![
                self.set_temp_pub(&v170, SExpr::Num(100.0)),
                self.set_temp_pub(
                    &vraw,
                    s_div(
                        s_mul(SExpr::Num(255.0), s_sub(v163.clone(), v165.clone())),
                        s_sub(SExpr::Num(255.0), v165.clone()),
                    ),
                ),
                self.set_temp_pub(
                    &v168,
                    s_add(
                        v166.clone(),
                        s_mul(
                            v167.clone(),
                            s_div(
                                s_add(
                                    s_div(
                                        s_mul(SExpr::Num(255.0), s_sub(v164.clone(), v165.clone())),
                                        s_sub(SExpr::Num(255.0), v165.clone()),
                                    ),
                                    s_sub(SExpr::Num(255.0), vraw.clone()),
                                ),
                                SExpr::Num(255.0),
                            ),
                        ),
                    ),
                ),
                self.set_temp_pub(
                    &v169,
                    s_sub(
                        s_mul(SExpr::Num(const_factor), vraw.clone()),
                        SExpr::Num(100.0),
                    ),
                ),
                self.set_temp_pub(
                    &v172,
                    s_sub(
                        SExpr::Num(100.0),
                        s_mul(SExpr::Num(const_factor), v165.clone()),
                    ),
                ),
            ],
            els: vec![
                self.set_temp_pub(&v170, SExpr::Num(-100.0)),
                self.set_temp_pub(
                    &v169,
                    s_mul(SExpr::Num(100.0), s_div(v165.clone(), v163.clone())),
                ),
                self.set_temp_pub(
                    &v168,
                    s_add(
                        v166.clone(),
                        s_mul(
                            v167.clone(),
                            s_div(s_sub(v164.clone(), v165.clone()), v163.clone()),
                        ),
                    ),
                ),
                self.set_temp_pub(&v172, s_mul(SExpr::Num(const_factor), v163.clone())),
            ],
        });

        out.push(SStmt::If {
            cond: s_or(
                s_eq(hv_alpha.clone(), SExpr::Text(String::new())),
                s_not(s_lt(hv_alpha.clone(), SExpr::Num(1.0))),
            ),
            then: vec![self.set_temp_pub(&v171, SExpr::Num(0.0))],
            els: vec![SStmt::If {
                cond: s_gt(hv_alpha.clone(), SExpr::Num(0.0)),
                then: vec![
                    self.set_temp_pub(
                        &hv_aden,
                        s_sub(
                            SExpr::Num(100.0),
                            s_mul(hv_alpha.clone(), s_sub(SExpr::Num(100.0), v172.clone())),
                        ),
                    ),
                    self.set_temp_pub(
                        &v171,
                        s_sub(
                            SExpr::Num(100.0),
                            s_mul(
                                SExpr::Num(100.0),
                                s_div(s_mul(hv_alpha.clone(), v172.clone()), hv_aden.clone()),
                            ),
                        ),
                    ),
                    self.set_temp_pub(&v172, hv_aden.clone()),
                ],
                els: vec![
                    self.set_temp_pub(&v171, SExpr::Num(100.0)),
                    self.set_temp_pub(&v172, SExpr::Num(100.0)),
                ],
            }],
        });
        out.push(SStmt::If {
            cond: s_not(s_gt(v172.clone(), SExpr::Num(0.0))),
            then: vec![self.set_temp_pub(&v171, SExpr::Num(100.0))],
            els: Vec::new(),
        });

        let entry = track.clone();
        let mut stamp_track = track.clone();
        let overrides1 = EffectOverride {
            brightness: Some(v169.clone()),
            ghost: Some(v171.clone()),
            fisheye: fisheye_override.clone(),
            ..EffectOverride::default()
        };
        let mut stamps = self.stamp_once(
            ctx,
            &mut stamp_track,
            coords.0.clone(),
            coords.1.clone(),
            coords.2.clone(),
            coords.3.clone(),
            costume.clone(),
            Some(v168.clone()),
            &overrides1,
        );
        let overrides2 = EffectOverride {
            brightness: Some(v170.clone()),
            ghost: Some(v172.clone()),
            fisheye: fisheye_override,
            ..EffectOverride::default()
        };
        // 2回目は同じ位置、向き、大きさ、コスチューム、色、魚眼のまま重ねる。
        // 変わる明るさと透明度だけを直前の1回目のあとで設定する。
        let mut second = vec![
            SStmt::SetEffect {
                effect: EFF_NAMES[EFF_BRIGHT],
                value: v170,
            },
            SStmt::SetEffect {
                effect: EFF_NAMES[EFF_GHOST],
                value: v172,
            },
            SStmt::Stamp,
        ];
        stamp_track.overwritten(EFF_BRIGHT..EFF_GHOST + 1);
        stamp_track.emitted[EFF_BRIGHT] = overrides2
            .brightness
            .as_ref()
            .and_then(SExpr::const_val)
            .map(|v| v.to_number());
        stamp_track.emitted[EFF_GHOST] = overrides2
            .ghost
            .as_ref()
            .and_then(SExpr::const_val)
            .map(|v| v.to_number());
        stamps.append(&mut second);
        let a_dynamic = hp.a.const_val().is_none();
        if a_dynamic {
            *track = Track::merge(&entry, &stamp_track);
            out.push(SStmt::If {
                cond: s_lt(hp.a.clone(), SExpr::Num(100.0)),
                then: stamps,
                els: Vec::new(),
            });
        } else {
            *track = stamp_track;
            out.extend(stamps);
        }
        out
    }

    fn channel_term_if(&mut self, idx: &SExpr, c_var: &SExpr, x_var: &SExpr) -> SStmt {
        let term = self.temp("hv_term", "~hv_term", true);
        let mut current = vec![self.set_temp_pub(&term, c_var.clone())];
        for (num_value, var) in [
            (4.0, Some(x_var.clone())),
            (3.0, None),
            (2.0, None),
            (1.0, Some(x_var.clone())),
            (0.0, Some(c_var.clone())),
        ] {
            let value_expr = match var {
                Some(v) => v,
                None => SExpr::Num(0.0),
            };
            current = vec![SStmt::If {
                cond: s_eq(idx.clone(), SExpr::Num(num_value)),
                then: vec![self.set_temp_pub(&term, value_expr)],
                els: current,
            }];
        }
        current.into_iter().next().unwrap()
    }

    fn const_num(expr: &SExpr) -> Option<f64> {
        expr.const_val().map(|v| v.to_number())
    }

    fn record_arc_need(&mut self, start: &SExpr, end: &SExpr, inn: &SExpr, out_s: &SExpr) {
        if self.suppress_shape_needs > 0 {
            return;
        }
        let inner_const = Self::const_num(inn);
        let outer_const = Self::const_num(out_s);
        if let (Some(mut inner), Some(mut outer)) = (inner_const, outer_const) {
            if inner > outer {
                std::mem::swap(&mut inner, &mut outer);
            }
            if inner == outer || outer <= 0.0 {
                return;
            }
        }
        let level = if let (Some(a), Some(b)) = (Self::const_num(start), Self::const_num(end)) {
            if a == b {
                return;
            }
            let (mut start_v, mut end_v) = if a > b { (b, a) } else { (a, b) };
            if (start_v - end_v).abs() > 360.0 {
                start_v = 0.0;
                end_v = 360.0;
            }
            let diff = end_v - start_v;
            if diff <= 0.0 {
                return;
            }
            let n = crate::ir::scratch_log10(360.0 / diff) * LOG2_10;
            if n.is_finite() {
                Some(n.ceil().clamp(0.0, 16.0) as u32)
            } else {
                None
            }
        } else {
            None
        };
        let ring = match (inner_const, outer_const) {
            (Some(inner), Some(_)) if inner <= 0.0 => Some(false),
            (Some(inner), Some(outer)) if inner > 0.0 && outer > 0.0 => Some(true),
            _ => None,
        };
        let mut record = |is_ring: bool| {
            if let Some(level) = level {
                if is_ring {
                    self.needs.arc_b_levels.insert(level);
                } else {
                    self.needs.arc_a_levels.insert(level);
                }
            } else if is_ring {
                self.needs.arc_b_all = true;
            } else {
                self.needs.arc_a_all = true;
            }
        };
        match ring {
            Some(value) => record(value),
            None => {
                record(false);
                record(true);
            }
        }
    }

    fn line_level(args: &[Expr]) -> Option<Option<i32>> {
        let nums: Option<Vec<f64>> = args
            .iter()
            .take(5)
            .map(|e| crate::generate::const_eval(e).map(|v| v.to_number()))
            .collect();
        let nums = nums?;
        let dx = nums[2] - nums[0];
        let dy = nums[3] - nums[1];
        let width = nums[4];
        let len = (dx * dx + dy * dy).sqrt();
        if width <= 0.0 || len <= 0.0 {
            return Some(None);
        }
        let n = (crate::ir::scratch_log10(len / width) * LOG2_10).floor();
        if !n.is_finite() || n >= 10.0 {
            Some(None)
        } else {
            Some(Some(n.max(-9.0) as i32))
        }
    }

    fn record_shape_need(&mut self, shape_const: Option<&str>, inn: &SExpr, out_s: &SExpr) {
        if self.suppress_shape_needs > 0 {
            return;
        }
        let Some(kind) = shape_const else {
            // 形は5種に絞れる。大きさが読めないので、各形の全段を残す。
            for kind in ["Rect", "Hex", "StarA", "StarB", "Arrow"] {
                self.needs.shape_all_levels.insert(kind.to_owned());
            }
            return;
        };
        let (Some(mut inner), Some(mut outer)) = (Self::const_num(inn), Self::const_num(out_s))
        else {
            self.needs.shape_all_levels.insert(kind.to_owned());
            return;
        };
        if inner > outer {
            std::mem::swap(&mut inner, &mut outer);
        }
        if inner < 0.0 {
            inner = 0.0;
        }
        if inner == outer || outer <= 0.0 {
            return;
        }
        let n = if inner == 0.0 {
            13.0
        } else {
            crate::ir::scratch_log10((inner / outer).ln() * -499.74995831248634) * LOG2_10
        };
        let level = if !n.is_finite() || n > 13.0 {
            13
        } else if n < 0.0 {
            0
        } else {
            n.ceil() as u32
        };
        self.needs
            .shape_levels
            .entry(kind.to_owned())
            .or_default()
            .insert(level);
    }

    // ---------- Line, Arc, Shape ----------

    fn const_nonneg_equal(a: &Expr, b: &Expr) -> bool {
        let (Some(x), Some(y)) = (
            crate::generate::const_eval(a),
            crate::generate::const_eval(b),
        ) else {
            return false;
        };
        x.to_number().max(0.0) == y.to_number().max(0.0)
    }

    fn gen_arc_builtin(&mut self, args: &[Expr], ctx: &Ctx, track: &mut Track) -> Vec<SStmt> {
        let hp = HsvaParams {
            h: self.lower_ez(&args[6], ctx),
            s: self.lower_ez(&args[7], ctx),
            v: self.lower_ez(&args[8], ctx),
            a: self.lower_ez(&args[9], ctx),
        };
        let no_cam = self.flag_spec_pub(&args[10], ctx);
        let x = self.lower_ez(&args[0], ctx);
        let y = self.lower_ez(&args[1], ctx);
        let start = self.lower_ez(&args[2], ctx);
        let end = self.lower_ez(&args[3], ctx);
        let inn = self.lower_ez(&args[4], ctx);
        let out_s = self.lower_ez(&args[5], ctx);
        if Self::const_nonneg_equal(&args[4], &args[5]) {
            return Vec::new();
        }
        self.gen_arc(ctx, track, x, y, start, end, inn, out_s, &hp, &no_cam)
    }

    #[allow(clippy::too_many_arguments)]
    fn gen_arc(
        &mut self,
        ctx: &Ctx,
        track: &mut Track,
        x: SExpr,
        y: SExpr,
        start: SExpr,
        end: SExpr,
        inn: SExpr,
        out_s: SExpr,
        hp: &HsvaParams,
        no_cam: &FlagSpec,
    ) -> Vec<SStmt> {
        self.needs.arc = true;
        self.record_arc_need(&start, &end, &inn, &out_s);
        let tx = self.temp("arc_x", "~arc_x", true);
        let ty = self.temp("arc_y", "~arc_y", true);
        let tstart = self.temp("arc_start", "~arc_start", true);
        let tend = self.temp("arc_end", "~arc_end", true);
        let tinn = self.temp("arc_inn", "~arc_inn", true);
        let tout = self.temp("arc_out", "~arc_out", true);
        let tn = self.temp("arc_n", "~arc_n", true);
        let trawn = self.temp("arc_rawn", "~arc_rawn", true);
        let tend2 = self.temp("arc_end2", "~arc_end2", true);
        let tfish = self.temp("arc_fish", "~arc_fish", true);
        let ttmp = self.temp("arc_tmp", "~arc_tmp", true);

        let mut body: Vec<SStmt> = vec![
            self.set_temp_pub(&tx, x),
            self.set_temp_pub(&ty, y),
            self.set_temp_pub(&tstart, start),
            self.set_temp_pub(&tend, end),
            self.set_temp_pub(&tinn, inn),
            self.set_temp_pub(&tout, out_s),
        ];
        body.push(SStmt::If {
            cond: s_gt(tinn.clone(), tout.clone()),
            then: vec![
                self.set_temp_pub(&ttmp, tinn.clone()),
                self.set_temp_pub(&tinn, tout.clone()),
                self.set_temp_pub(&tout, ttmp.clone()),
            ],
            els: Vec::new(),
        });
        body.push(SStmt::If {
            cond: s_lt(tinn.clone(), SExpr::Num(0.0)),
            then: vec![self.set_temp_pub(&tinn, SExpr::Num(0.0))],
            els: Vec::new(),
        });
        body.push(SStmt::If {
            cond: s_gt(tstart.clone(), tend.clone()),
            then: vec![
                self.set_temp_pub(&ttmp, tstart.clone()),
                self.set_temp_pub(&tstart, tend.clone()),
                self.set_temp_pub(&tend, ttmp.clone()),
            ],
            els: Vec::new(),
        });
        body.push(SStmt::If {
            cond: s_gt(
                s_math(MathOp::Abs, s_sub(tstart.clone(), tend.clone())),
                SExpr::Num(360.0),
            ),
            then: vec![
                self.set_temp_pub(&tstart, SExpr::Num(0.0)),
                self.set_temp_pub(&tend, SExpr::Num(360.0)),
            ],
            els: Vec::new(),
        });
        let mut out_body = std::mem::take(&mut body);
        let mut body: Vec<SStmt> = vec![
            self.set_temp_pub(
                &trawn,
                s_mul(
                    s_math(
                        MathOp::Log,
                        s_div(SExpr::Num(360.0), s_sub(tend.clone(), tstart.clone())),
                    ),
                    SExpr::Num(LOG2_10),
                ),
            ),
            self.set_temp_pub(&tn, s_math(MathOp::Ceiling, trawn.clone())),
        ];
        body.push(SStmt::If {
            cond: s_lt(tn.clone(), SExpr::Num(0.0)),
            then: vec![self.set_temp_pub(&tn, SExpr::Num(0.0))],
            els: Vec::new(),
        });
        body.push(SStmt::If {
            cond: s_gt(tn.clone(), SExpr::Num(16.0)),
            then: vec![self.set_temp_pub(&tn, SExpr::Num(16.0))],
            els: Vec::new(),
        });
        body.push(self.set_temp_pub(
            &tend2,
            s_sub(
                s_add(tend.clone(), SExpr::Num(90.0)),
                s_div(
                    SExpr::Num(360.0),
                    s_math(
                        MathOp::Exp,
                        s_mul(tn.clone(), SExpr::Num(std::f64::consts::LN_2)),
                    ),
                ),
            ),
        ));
        let fish_formula = s_mul(
            s_sub(
                s_math(
                    MathOp::Abs,
                    s_div(
                        SExpr::Num(-std::f64::consts::LN_2),
                        s_math(MathOp::Ln, s_div(tinn.clone(), tout.clone())),
                    ),
                ),
                SExpr::Num(1.0),
            ),
            SExpr::Num(100.0),
        );
        body.push(SStmt::If {
            cond: s_gt(tinn.clone(), SExpr::Num(0.0)),
            then: vec![self.set_temp_pub(&tfish, fish_formula)],
            els: vec![self.set_temp_pub(&tfish, SExpr::Num(0.0))],
        });

        let size_expr = s_mul(tout.clone(), SExpr::Num(0.3333));
        let contains_cond = s_contains(trawn.clone(), SExpr::Text(".".to_owned()));
        let no_hue = FlagSpec::konst(false);

        let entry = track.clone();
        let mut then_track = entry.clone();
        let mut b_stmts = self.hsva_stamp(
            ctx,
            &mut then_track,
            (
                tx.clone(),
                ty.clone(),
                s_add(tstart.clone(), SExpr::Num(90.0)),
                size_expr.clone(),
            ),
            s_join(SExpr::Text("Shapes//ArcB".to_owned()), tn.clone()),
            hp,
            no_cam,
            &no_hue,
            Some(tfish.clone()),
        );
        let second_b = self.hsva_stamp(
            ctx,
            &mut then_track,
            (tx.clone(), ty.clone(), tend2.clone(), size_expr.clone()),
            s_join(SExpr::Text("Shapes//ArcB".to_owned()), tn.clone()),
            hp,
            no_cam,
            &no_hue,
            Some(tfish.clone()),
        );
        b_stmts.push(SStmt::If {
            cond: contains_cond.clone(),
            then: second_b,
            els: Vec::new(),
        });
        let mut else_track = entry.clone();
        let mut a_stmts = self.hsva_stamp(
            ctx,
            &mut else_track,
            (
                tx.clone(),
                ty.clone(),
                s_add(tstart.clone(), SExpr::Num(90.0)),
                size_expr.clone(),
            ),
            s_join(SExpr::Text("Shapes//ArcA".to_owned()), tn.clone()),
            hp,
            no_cam,
            &no_hue,
            Some(SExpr::Num(0.0)),
        );
        // second_b の変数を使い回すため、ArcA の2つ目を作り直す。
        let second_a = self.hsva_stamp(
            ctx,
            &mut else_track,
            (tx.clone(), ty.clone(), tend2.clone(), size_expr.clone()),
            s_join(SExpr::Text("Shapes//ArcA".to_owned()), tn.clone()),
            hp,
            no_cam,
            &no_hue,
            Some(SExpr::Num(0.0)),
        );
        a_stmts.push(SStmt::If {
            cond: contains_cond,
            then: second_a,
            els: Vec::new(),
        });
        *track = Track::merge(&then_track, &else_track);
        body.push(SStmt::If {
            cond: s_gt(tinn.clone(), SExpr::Num(0.0)),
            then: b_stmts,
            els: a_stmts,
        });

        out_body.push(SStmt::If {
            cond: s_and(
                s_not(s_eq(tinn.clone(), tout.clone())),
                s_gt(tout.clone(), SExpr::Num(0.0)),
            ),
            then: body,
            els: Vec::new(),
        });
        out_body
    }

    #[allow(clippy::too_many_arguments)]
    fn shockwave_draw(
        &mut self,
        kind: &str,
        x: SExpr,
        y: SExpr,
        dir: SExpr,
        inn: SExpr,
        out_s: SExpr,
        hp: &HsvaParams,
        no_cam: &FlagSpec,
        inner_angle: &SExpr,
        ctx: &Ctx,
        track: &mut Track,
    ) -> Vec<SStmt> {
        match kind {
            "Circle" | "Half" | "Quarter" | "Eighth" => {
                let spread = match kind {
                    "Half" => 180.0,
                    "Quarter" => 90.0,
                    "Eighth" => 45.0,
                    _ => 360.0,
                };
                let start_angle = s_sub(dir, SExpr::Num(90.0));
                self.gen_arc(
                    ctx,
                    track,
                    x,
                    y,
                    start_angle.clone(),
                    s_add(start_angle, SExpr::Num(spread)),
                    inn,
                    out_s,
                    hp,
                    no_cam,
                )
            }
            "RB" => self.gen_shape_core(
                SExpr::Text("Rect".to_owned()),
                Some("Rect".to_owned()),
                x,
                y,
                inn,
                out_s,
                dir,
                hp,
                no_cam,
                Some(inner_angle.clone()),
                ctx,
                track,
            ),
            "Rect" | "Hex" | "StarA" | "StarB" => self.gen_shape_core(
                SExpr::Text(kind.to_owned()),
                Some(kind.to_owned()),
                x,
                y,
                inn,
                out_s,
                dir,
                hp,
                no_cam,
                None,
                ctx,
                track,
            ),
            _ => {
                self.warn(format!("Unknown Shockwave shape: {kind}"));
                Vec::new()
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn gen_shockwave_sequence(
        &mut self,
        args: &[Expr],
        ctx: &Ctx,
        track: &mut Track,
        block_id: u32,
        kind: &str,
        grid: f64,
        frames: u32,
        stroke_ratio: f64,
        _fps: f64,
    ) -> Vec<SStmt> {
        let need = ShockwaveNeed::new(kind, grid, frames, stroke_ratio);
        if !self.needs.shockwaves.contains(&need) {
            self.needs.shockwaves.push(need.clone());
        }

        let start_s = self.lower_ez(&args[1], ctx);
        let length_s = self.lower_ez(&args[2], ctx);
        let x_s = self.lower_ez(&args[3], ctx);
        let y_s = self.lower_ez(&args[4], ctx);
        let dir_s = self.lower_ez(&args[5], ctx);
        let size_s = self.lower_ez(&args[6], ctx);
        let hp = HsvaParams {
            h: self.lower_ez(&args[8], ctx),
            s: self.lower_ez(&args[9], ctx),
            v: self.lower_ez(&args[10], ctx),
            a: self.lower_ez(&args[11], ctx),
        };
        let no_shadow = self.flag_spec_pub(&args[12], ctx);
        let sw_s = self.lower_ez(&args[13], ctx);
        let hp_stroke = HsvaParams {
            h: self.lower_ez(&args[14], ctx),
            s: self.lower_ez(&args[15], ctx),
            v: self.lower_ez(&args[16], ctx),
            a: self.lower_ez(&args[17], ctx),
        };
        let no_cam = self.flag_spec_pub(&args[18], ctx);
        let no_hue = FlagSpec::konst(false);

        let t_temp = self.temp("sw_t", "~sw_t", true);
        let sqrt_temp = self.temp("sw_sqrt", "~sw_sqrt", true);
        let outer_temp = self.temp("sw_outer", "~sw_outer", true);
        let inner_temp = self.temp("sw_inner", "~sw_inner", true);
        let inner_rb_temp = self.temp("sw_inner_rb", "~sw_inner_rb", true);
        let frame_temp = self.temp("sw_frame", "~sw_frame", true);
        let size_key = format!("sw_size_{block_id}");
        let size_name = format!("~swsize{block_id}");
        let size_store = self.temp(&size_key, &size_name, true);
        let beat = self.clock_temp_pub(Clock::Beat);

        // コマの境界では timer の最後の1桁だけで前のコマになることがある。
        // 計時の誤差よりずっと小さい値を足して、境界を次のコマにそろえる。
        let idx_expr = s_math(
            MathOp::Floor,
            s_add(
                s_mul(t_temp.clone(), SExpr::Num(f64::from(frames))),
                SExpr::Num(1.0e-9),
            ),
        );
        let outer_costume = s_join(SExpr::Text(need.outer_prefix()), frame_temp.clone());
        let body_costume = s_join(SExpr::Text(need.body_prefix()), frame_temp.clone());
        // 340px の絵に最後の直径 300px を描いてある。大きさはその比で毎回決める。
        let stamp_size = s_div(size_store.clone(), SExpr::Num(3.0));
        let draw = |g: &mut Gen<'a>,
                    track: &mut Track,
                    x: SExpr,
                    y: SExpr,
                    costume: SExpr,
                    hp: &HsvaParams|
         -> Vec<SStmt> {
            g.hsva_stamp(
                ctx,
                track,
                (x, y, dir_s.clone(), stamp_size.clone()),
                costume,
                hp,
                &no_cam,
                &no_hue,
                None,
            )
        };

        let hp_shadow = HsvaParams {
            h: SExpr::Num(0.0),
            s: SExpr::Num(0.0),
            v: SExpr::Num(0.0),
            a: SExpr::Num(90.0),
        };
        let mut stmts: Vec<SStmt> = Vec::new();
        match no_shadow.konst {
            Some(true) => {}
            Some(false) => stmts.extend(draw(
                self,
                track,
                s_add(x_s.clone(), SExpr::Num(5.0)),
                s_sub(y_s.clone(), SExpr::Num(5.0)),
                outer_costume.clone(),
                &hp_shadow,
            )),
            None => {
                let entry = track.clone();
                let then_track = entry.clone();
                let mut else_track = entry.clone();
                let shadow_stmts = draw(
                    self,
                    &mut else_track,
                    s_add(x_s.clone(), SExpr::Num(5.0)),
                    s_sub(y_s.clone(), SExpr::Num(5.0)),
                    outer_costume.clone(),
                    &hp_shadow,
                );
                *track = Track::merge(&then_track, &else_track);
                stmts.push(SStmt::If {
                    cond: no_shadow.expr.clone(),
                    then: Vec::new(),
                    els: shadow_stmts,
                });
            }
        }
        if stroke_ratio > 0.0 {
            stmts.extend(draw(
                self,
                track,
                x_s.clone(),
                y_s.clone(),
                outer_costume,
                &hp_stroke,
            ));
        }
        let inner_var = if kind == "RB" {
            inner_rb_temp.clone()
        } else {
            inner_temp.clone()
        };
        let body_inner = s_add(inner_var, sw_s.clone());
        let body_outer = s_sub(outer_temp.clone(), sw_s);
        let body_stmts = draw(self, track, x_s, y_s, body_costume, &hp);
        stmts.push(SStmt::If {
            cond: s_lt(body_inner, body_outer),
            then: body_stmts,
            els: Vec::new(),
        });

        let mut inner_stmts = vec![
            self.set_temp_pub(&size_store, size_s),
            self.set_temp_pub(
                &t_temp,
                s_div(s_sub(beat.clone(), start_s.clone()), length_s.clone()),
            ),
            self.set_temp_pub(&sqrt_temp, s_math(MathOp::Sqrt, t_temp.clone())),
            self.set_temp_pub(
                &outer_temp,
                s_mul(
                    size_store.clone(),
                    s_sub(
                        SExpr::Num(1.0),
                        s_pow(s_sub(SExpr::Num(1.0), t_temp.clone()), SExpr::Num(5.0)),
                    ),
                ),
            ),
            self.set_temp_pub(
                &inner_temp,
                s_mul(
                    s_mul(
                        size_store.clone(),
                        s_sub(
                            SExpr::Num(1.0),
                            s_pow(s_sub(SExpr::Num(1.0), t_temp.clone()), SExpr::Num(3.6)),
                        ),
                    ),
                    s_sub(
                        SExpr::Num(1.0),
                        s_pow(s_sub(SExpr::Num(1.0), t_temp.clone()), SExpr::Num(5.0)),
                    ),
                ),
            ),
            self.set_temp_pub(
                &inner_rb_temp,
                s_mul(
                    outer_temp.clone(),
                    s_sub(
                        SExpr::Num(1.0),
                        s_pow(s_sub(SExpr::Num(1.0), sqrt_temp.clone()), SExpr::Num(2.0)),
                    ),
                ),
            ),
            self.set_temp_pub(&frame_temp, idx_expr),
            SStmt::If {
                cond: s_gt(frame_temp.clone(), SExpr::Num(f64::from(frames - 1))),
                then: vec![self.set_temp_pub(&frame_temp, SExpr::Num(f64::from(frames - 1)))],
                els: Vec::new(),
            },
        ];
        inner_stmts.extend(stmts);

        let cond = s_and(
            s_gt(beat.clone(), start_s.clone()),
            s_lt(beat, s_add(start_s, length_s)),
        );
        vec![SStmt::If {
            cond,
            then: inner_stmts,
            els: Vec::new(),
        }]
    }

    /// 連番に必要な定数を集める。縁を引くときは太さと最後の大きさの比も必要。
    fn shockwave_sequence_plan(
        &mut self,
        args: &[Expr],
    ) -> Result<(String, f64, u32, f64, f64), String> {
        let shape_const = crate::generate::const_eval(&args[0]).map(|v| v.to_scratch_string());
        let Some(kind) = shape_const else {
            return Err("shape".to_owned());
        };
        let Some(grid) = crate::generate::const_eval(&args[7]).map(|v| v.to_number()) else {
            return Err("grid width".to_owned());
        };
        let Some(start) = crate::generate::const_eval(&args[1]).map(|v| v.to_number()) else {
            return Err("start time".to_owned());
        };
        let Some(length) = crate::generate::const_eval(&args[2]).map(|v| v.to_number()) else {
            return Err("length".to_owned());
        };
        if length <= 0.0 {
            return Ok((kind, grid, 1, 0.0, self.project().stage.fps));
        }
        let mut fps = self.project().stage.fps;
        for section in &self.project().timeline.sections {
            if section.start <= start && start < section.end {
                if let Some(value) = section.fps
                    && value.is_finite()
                    && value > 0.0
                {
                    fps = value;
                }
                break;
            }
        }
        let bpm = self.project().timeline.bpm;
        let frame_value = length * 60.0 / bpm * fps;
        if !frame_value.is_finite() || frame_value <= 0.0 || fps <= 0.0 || bpm <= 0.0 {
            return Err("length".to_owned());
        }
        let frames = frame_value.ceil().max(1.0) as u32;
        if frames > 240 {
            self.warn(format!(
                "Shockwave needs {frames} sequence frames, so it was reduced to 240"
            ));
        }
        let frames = frames.min(240);
        let size_const = crate::generate::const_eval(&args[6]).map(|v| v.to_number());
        let stroke_const = crate::generate::const_eval(&args[13]).map(|v| v.to_number());
        let stroke = stroke_const.unwrap_or(f64::NAN);
        let ratio = if stroke.is_finite() && stroke <= 0.0 {
            0.0
        } else if let (Some(size), Some(sw)) = (size_const, stroke_const) {
            if size != 0.0 && sw > 0.0 {
                sw / size
            } else {
                0.0
            }
        } else {
            return Err("stroke width and size".to_owned());
        };
        Ok((kind, grid, frames, ratio, fps))
    }

    fn gen_shockwave(
        &mut self,
        args: &[Expr],
        ctx: &Ctx,
        track: &mut Track,
        block_id: u32,
    ) -> Vec<SStmt> {
        let grid_const = crate::generate::const_eval(&args[7]).map(|v| v.to_number());
        let shape_const = crate::generate::const_eval(&args[0]).map(|v| v.to_scratch_string());
        const KINDS: [&str; 9] = [
            "Circle", "Half", "Quarter", "Eighth", "Rect", "Hex", "StarA", "StarB", "RB",
        ];
        if let Some(name) = shape_const.as_deref()
            && !KINDS.contains(&name)
        {
            self.warn(format!("Unknown Shockwave shape: {name}"));
            return Vec::new();
        }

        if crate::generate::const_eval(&args[2]).is_some_and(|v| v.to_number() <= 0.0)
            || crate::generate::const_eval(&args[6]).is_some_and(|v| v.to_number() <= 0.0)
        {
            return Vec::new();
        }

        // 連番にできるときは1コマ1回のスタンプにする。格子付きは連番以外では描けない。
        let sequence_result = self.shockwave_sequence_plan(args);
        if let Ok((kind, grid, frames, ratio, fps)) = sequence_result.as_ref() {
            return self.gen_shockwave_sequence(
                args, ctx, track, block_id, kind, *grid, *frames, *ratio, *fps,
            );
        }
        if grid_const != Some(0.0) {
            let what = sequence_result.unwrap_err();
            self.error(format!(
                "Could not determine the {what} of a gridded Shockwave at build time"
            ));
            return Vec::new();
        }

        let start_s = self.lower_ez(&args[1], ctx);
        let length_s = self.lower_ez(&args[2], ctx);
        let x_s = self.lower_ez(&args[3], ctx);
        let y_s = self.lower_ez(&args[4], ctx);
        let dir_s = self.lower_ez(&args[5], ctx);
        let size_s = self.lower_ez(&args[6], ctx);
        let hp = HsvaParams {
            h: self.lower_ez(&args[8], ctx),
            s: self.lower_ez(&args[9], ctx),
            v: self.lower_ez(&args[10], ctx),
            a: self.lower_ez(&args[11], ctx),
        };
        let no_shadow = self.flag_spec_pub(&args[12], ctx);
        let sw_s = self.lower_ez(&args[13], ctx);
        let hp_stroke = HsvaParams {
            h: self.lower_ez(&args[14], ctx),
            s: self.lower_ez(&args[15], ctx),
            v: self.lower_ez(&args[16], ctx),
            a: self.lower_ez(&args[17], ctx),
        };
        let no_cam = self.flag_spec_pub(&args[18], ctx);
        let sw_const = crate::generate::const_eval(&args[13]).map(|v| v.to_number());

        let t_temp = self.temp("sw_t", "~sw_t", true);
        let sqrt_temp = self.temp("sw_sqrt", "~sw_sqrt", true);
        let one_t_temp = self.temp("sw_one_t", "~sw_one_t", true);
        let pow5_temp = self.temp("sw_pow5", "~sw_pow5", true);
        let outer_temp = self.temp("sw_outer", "~sw_outer", true);
        let inner_temp = self.temp("sw_inner", "~sw_inner", true);
        let inner_rb_temp = self.temp("sw_inner_rb", "~sw_inner_rb", true);
        let angle_temp = self.temp("sw_angle", "~sw_angle", true);
        let beat = self.clock_temp_pub(Clock::Beat);

        let build_kind = |g: &mut Gen<'a>, kind: &str, track: &mut Track| -> Vec<SStmt> {
            let inner_var = if kind == "RB" {
                inner_rb_temp.clone()
            } else {
                inner_temp.clone()
            };
            let hp_shadow = HsvaParams {
                h: SExpr::Num(0.0),
                s: SExpr::Num(0.0),
                v: SExpr::Num(0.0),
                a: SExpr::Num(90.0),
            };
            let mut stmts: Vec<SStmt> = Vec::new();
            let draw_shadow = |g: &mut Gen<'a>, track: &mut Track| -> Vec<SStmt> {
                g.shockwave_draw(
                    kind,
                    s_add(x_s.clone(), SExpr::Num(5.0)),
                    s_sub(y_s.clone(), SExpr::Num(5.0)),
                    dir_s.clone(),
                    inner_var.clone(),
                    outer_temp.clone(),
                    &hp_shadow,
                    &no_cam,
                    &angle_temp,
                    ctx,
                    track,
                )
            };
            match no_shadow.konst {
                Some(true) => {}
                Some(false) => stmts.extend(draw_shadow(g, track)),
                None => {
                    let entry = track.clone();
                    let then_track = entry.clone();
                    let mut else_track = entry.clone();
                    let shadow_stmts = draw_shadow(g, &mut else_track);
                    *track = Track::merge(&then_track, &else_track);
                    stmts.push(SStmt::If {
                        cond: no_shadow.expr.clone(),
                        then: Vec::new(),
                        els: shadow_stmts,
                    });
                }
            }
            match sw_const {
                Some(v) if v <= 0.0 => {}
                Some(_) => {
                    stmts.extend(g.shockwave_draw(
                        kind,
                        x_s.clone(),
                        y_s.clone(),
                        dir_s.clone(),
                        inner_var.clone(),
                        outer_temp.clone(),
                        &hp_stroke,
                        &no_cam,
                        &angle_temp,
                        ctx,
                        track,
                    ));
                }
                None => {
                    let entry = track.clone();
                    let mut then_track = entry.clone();
                    let stroke_stmts = g.shockwave_draw(
                        kind,
                        x_s.clone(),
                        y_s.clone(),
                        dir_s.clone(),
                        inner_var.clone(),
                        outer_temp.clone(),
                        &hp_stroke,
                        &no_cam,
                        &angle_temp,
                        ctx,
                        &mut then_track,
                    );
                    *track = Track::merge(&entry, &then_track);
                    stmts.push(SStmt::If {
                        cond: s_gt(sw_s.clone(), SExpr::Num(0.0)),
                        then: stroke_stmts,
                        els: Vec::new(),
                    });
                }
            }
            let body_inner = s_add(inner_var.clone(), sw_s.clone());
            let body_outer = s_sub(outer_temp.clone(), sw_s.clone());
            let body_stmts = g.shockwave_draw(
                kind,
                x_s.clone(),
                y_s.clone(),
                dir_s.clone(),
                body_inner.clone(),
                body_outer.clone(),
                &hp,
                &no_cam,
                &angle_temp,
                ctx,
                track,
            );
            stmts.push(SStmt::If {
                cond: s_lt(body_inner, body_outer),
                then: body_stmts,
                els: Vec::new(),
            });
            stmts
        };

        let prelude_for = |g: &Gen<'a>, kind: Option<&str>| -> Vec<SStmt> {
            let mut prelude = vec![
                g.set_temp_pub(
                    &t_temp,
                    s_div(s_sub(beat.clone(), start_s.clone()), length_s.clone()),
                ),
                g.set_temp_pub(&one_t_temp, s_sub(SExpr::Num(1.0), t_temp.clone())),
                g.set_temp_pub(&pow5_temp, s_pow(one_t_temp.clone(), SExpr::Num(5.0))),
                g.set_temp_pub(
                    &outer_temp,
                    s_mul(size_s.clone(), s_sub(SExpr::Num(1.0), pow5_temp.clone())),
                ),
            ];
            if kind != Some("RB") {
                prelude.push(g.set_temp_pub(
                    &inner_temp,
                    s_mul(
                        s_mul(
                            size_s.clone(),
                            s_sub(SExpr::Num(1.0), s_pow(one_t_temp.clone(), SExpr::Num(3.6))),
                        ),
                        s_sub(SExpr::Num(1.0), pow5_temp.clone()),
                    ),
                ));
            }
            if kind != Some("Circle")
                && kind != Some("Half")
                && kind != Some("Quarter")
                && kind != Some("Eighth")
                && kind != Some("Rect")
                && kind != Some("Hex")
                && kind != Some("StarA")
                && kind != Some("StarB")
            {
                prelude.extend([
                    g.set_temp_pub(&sqrt_temp, s_math(MathOp::Sqrt, t_temp.clone())),
                    g.set_temp_pub(
                        &inner_rb_temp,
                        s_mul(
                            outer_temp.clone(),
                            s_sub(
                                SExpr::Num(1.0),
                                s_pow(s_sub(SExpr::Num(1.0), sqrt_temp.clone()), SExpr::Num(2.0)),
                            ),
                        ),
                    ),
                    g.set_temp_pub(
                        &angle_temp,
                        s_mul(SExpr::Num(-30.0), s_sub(SExpr::Num(1.0), sqrt_temp.clone())),
                    ),
                ]);
            }
            prelude
        };

        let cond = s_and(
            s_gt(beat.clone(), start_s.clone()),
            s_lt(beat.clone(), s_add(start_s.clone(), length_s.clone())),
        );
        let inner_stmts = match shape_const.as_deref() {
            Some(kind) => {
                let mut stmts = prelude_for(self, Some(kind));
                stmts.extend(build_kind(self, kind, track));
                stmts
            }
            None => {
                let shape_s = self.lower_ez(&args[0], ctx);
                let entry = track.clone();
                let mut branches: Vec<(String, Vec<SStmt>)> = Vec::new();
                let mut end_tracks: Vec<Track> = Vec::new();
                for kind in KINDS {
                    let mut t = entry.clone();
                    let mut branch = prelude_for(self, Some(kind));
                    branch.extend(build_kind(self, kind, &mut t));
                    branches.push((kind.to_owned(), branch));
                    end_tracks.push(t);
                }
                let mut merged = end_tracks[0].clone();
                for t in end_tracks.iter().skip(1) {
                    merged = Track::merge(&merged, t);
                }
                *track = merged;
                let mut current = branches.last().map(|(_, b)| b.clone()).unwrap_or_default();
                for (kind_name, branch) in branches.iter().rev().skip(1) {
                    current = vec![SStmt::If {
                        cond: s_eq(shape_s.clone(), SExpr::Text(kind_name.clone())),
                        then: branch.clone(),
                        els: current,
                    }];
                }
                vec![SStmt::If {
                    cond: s_eq(shape_s, SExpr::Text(branches[0].0.clone())),
                    then: branches[0].1.clone(),
                    els: current,
                }]
            }
        };
        vec![SStmt::If {
            cond,
            then: inner_stmts,
            els: Vec::new(),
        }]
    }

    fn gen_shape(&mut self, args: &[Expr], ctx: &Ctx, track: &mut Track) -> Vec<SStmt> {
        let shape_const = crate::generate::const_eval(&args[0]).map(|v| v.to_scratch_string());
        let hp = HsvaParams {
            h: self.lower_ez(&args[6], ctx),
            s: self.lower_ez(&args[7], ctx),
            v: self.lower_ez(&args[8], ctx),
            a: self.lower_ez(&args[9], ctx),
        };
        let no_cam = self.flag_spec_pub(&args[10], ctx);
        let type_s = self.lower_ez(&args[0], ctx);
        let x = self.lower_ez(&args[1], ctx);
        let y = self.lower_ez(&args[2], ctx);
        let inn_s = self.lower_ez(&args[3], ctx);
        let out_s_v = self.lower_ez(&args[4], ctx);
        let dir_s = self.lower_ez(&args[5], ctx);
        if Self::const_nonneg_equal(&args[3], &args[4]) {
            return Vec::new();
        }
        self.gen_shape_core(
            type_s,
            shape_const,
            x,
            y,
            inn_s,
            out_s_v,
            dir_s,
            &hp,
            &no_cam,
            None,
            ctx,
            track,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn gen_shape_core(
        &mut self,
        type_s: SExpr,
        shape_const: Option<String>,
        x: SExpr,
        y: SExpr,
        inn_s: SExpr,
        out_s_v: SExpr,
        dir_s: SExpr,
        hp: &HsvaParams,
        no_cam: &FlagSpec,
        inner_angle: Option<SExpr>,
        ctx: &Ctx,
        track: &mut Track,
    ) -> Vec<SStmt> {
        if let Some(name) = shape_const.as_deref()
            && !["Rect", "Hex", "StarA", "StarB", "Arrow"].contains(&name)
        {
            self.warn(format!("Unknown shape for Shape: {name}"));
            return Vec::new();
        }
        self.needs.shape = true;
        if let Some(name) = shape_const.as_deref()
            && !self.needs.shape_kinds.contains(&name.to_owned())
        {
            self.needs.shape_kinds.push(name.to_owned());
        }
        self.record_shape_need(shape_const.as_deref(), &inn_s, &out_s_v);
        let no_hue = FlagSpec::konst(false);

        let tinn = self.temp("shp_inn", "~shp_inn", true);
        let tout = self.temp("shp_out", "~shp_out", true);
        let tn = self.temp("shp_n", "~shp_n", true);
        let ttmp = self.temp("shp_tmp", "~shp_tmp", true);

        let mut body: Vec<SStmt> = vec![
            self.set_temp_pub(&tinn, inn_s),
            self.set_temp_pub(&tout, out_s_v),
        ];
        body.push(SStmt::If {
            cond: s_gt(tinn.clone(), tout.clone()),
            then: vec![
                self.set_temp_pub(&ttmp, tinn.clone()),
                self.set_temp_pub(&tinn, tout.clone()),
                self.set_temp_pub(&tout, ttmp.clone()),
            ],
            els: Vec::new(),
        });
        body.push(SStmt::If {
            cond: s_lt(tinn.clone(), SExpr::Num(0.0)),
            then: vec![self.set_temp_pub(&tinn, SExpr::Num(0.0))],
            els: Vec::new(),
        });

        let mut out_body = std::mem::take(&mut body);
        let mut inner_body: Vec<SStmt> = Vec::new();
        inner_body.push(self.set_temp_pub(
            &tn,
            s_math(
                MathOp::Ceiling,
                s_mul(
                    s_math(
                        MathOp::Log,
                        s_mul(
                            s_math(MathOp::Ln, s_div(tinn.clone(), tout.clone())),
                            SExpr::Num(-499.74995831248634),
                        ),
                    ),
                    SExpr::Num(LOG2_10),
                ),
            ),
        ));
        let costume_for = |gen_type: &SExpr, suffix: SExpr| {
            s_join(
                s_join(SExpr::Text("Shapes//".to_owned()), gen_type.clone()),
                suffix,
            )
        };
        let outer_size = s_mul(tout.clone(), SExpr::Num(0.3333));
        let inner_size = s_mul(
            s_div(
                tinn.clone(),
                s_math(
                    MathOp::Exp,
                    s_mul(
                        s_math(MathOp::Ln, SExpr::Num(0.999)),
                        s_math(
                            MathOp::Exp,
                            s_mul(tn.clone(), SExpr::Num(std::f64::consts::LN_2)),
                        ),
                    ),
                ),
            ),
            SExpr::Num(0.3333),
        );
        let inner_dir = match &inner_angle {
            Some(a) => s_add(dir_s.clone(), a.clone()),
            None => dir_s.clone(),
        };
        let entry = track.clone();
        let mut big_track = entry.clone();
        let big_stmts = self.hsva_stamp(
            ctx,
            &mut big_track,
            (x.clone(), y.clone(), dir_s.clone(), outer_size.clone()),
            costume_for(&type_s, SExpr::Num(13.0)),
            hp,
            no_cam,
            &no_hue,
            None,
        );
        let mut normal_track = entry.clone();
        let mut normal_stmts = self.hsva_stamp(
            ctx,
            &mut normal_track,
            (x.clone(), y.clone(), dir_s.clone(), outer_size.clone()),
            costume_for(&type_s, tn.clone()),
            hp,
            no_cam,
            &no_hue,
            None,
        );
        let mut second = self.hsva_stamp(
            ctx,
            &mut normal_track,
            (x, y, inner_dir, inner_size),
            costume_for(&type_s, tn.clone()),
            hp,
            no_cam,
            &no_hue,
            None,
        );
        normal_stmts.append(&mut second);
        *track = Track::merge(&big_track, &normal_track);
        inner_body.push(SStmt::If {
            cond: s_gt(tn.clone(), SExpr::Num(13.0)),
            then: big_stmts,
            els: normal_stmts,
        });
        let draw_body = vec![SStmt::If {
            cond: s_lt(SExpr::Num(0.0), tout.clone()),
            then: inner_body,
            els: Vec::new(),
        }];
        out_body.push(SStmt::If {
            cond: s_not(s_eq(tinn.clone(), tout.clone())),
            then: draw_body,
            els: Vec::new(),
        });
        out_body
    }

    fn gen_line(&mut self, args: &[Expr], ctx: &Ctx, track: &mut Track) -> Vec<SStmt> {
        let hp = HsvaParams {
            h: self.lower_ez(&args[5], ctx),
            s: self.lower_ez(&args[6], ctx),
            v: self.lower_ez(&args[7], ctx),
            a: self.lower_ez(&args[8], ctx),
        };
        let weighted = self.flag_spec_pub(&args[9], ctx);
        let shadow_flag = self.flag_spec_pub(&args[10], ctx);
        let no_cam = self.flag_spec_pub(&args[11], ctx);
        let no_hue = FlagSpec::konst(false);

        let x1 = self.temp("ln_x1", "~ln_x1", true);
        let y1 = self.temp("ln_y1", "~ln_y1", true);
        let x2 = self.temp("ln_x2", "~ln_x2", true);
        let y2 = self.temp("ln_y2", "~ln_y2", true);
        let dx_t = self.temp("ln_dx", "~ln_dx", true);
        let dy_t = self.temp("ln_dy", "~ln_dy", true);
        let w = self.temp("ln_w", "~ln_w", true);
        let len = self.temp("ln_len", "~ln_len", true);
        let dir_t = self.temp("ln_dir", "~ln_dir", true);
        let ang_t = self.temp("ln_ang", "~ln_ang", true);
        let hyp_t = self.temp("ln_hyp", "~ln_hyp", true);
        let ghost_t = self.temp("ln_ghost", "~ln_ghost", true);
        let cnt_t = self.temp("ln_cnt", "~ln_cnt", true);
        let t_t = self.temp("ln_t", "~ln_t", true);
        let n_t = self.temp("ln_n", "~ln_n", true);
        let f_t = self.temp("ln_f", "~ln_f", true);
        let dxf_t = self.temp("ln_dxf", "~ln_dxf", true);
        let dyf_t = self.temp("ln_dyf", "~ln_dyf", true);
        let w2_t = self.temp("ln_w2", "~ln_w2", true);

        let x1_s = self.lower_ez(&args[0], ctx);
        let y1_s = self.lower_ez(&args[1], ctx);
        let x2_s = self.lower_ez(&args[2], ctx);
        let y2_s = self.lower_ez(&args[3], ctx);
        let w_s = self.lower_ez(&args[4], ctx);
        let mut out: Vec<SStmt> = vec![
            self.set_temp_pub(&x1, x1_s),
            self.set_temp_pub(&y1, y1_s),
            self.set_temp_pub(&x2, x2_s),
            self.set_temp_pub(&y2, y2_s),
            self.set_temp_pub(&dx_t, s_sub(x2.clone(), x1.clone())),
            self.set_temp_pub(&dy_t, s_sub(y2.clone(), y1.clone())),
            self.set_temp_pub(&w, w_s),
        ];
        out.push(self.set_temp_pub(
            &len,
            s_math(
                MathOp::Sqrt,
                s_add(
                    s_mul(dx_t.clone(), dx_t.clone()),
                    s_mul(dy_t.clone(), dy_t.clone()),
                ),
            ),
        ));
        let static_line_level = Self::line_level(&args[..5]);
        let width_const = crate::generate::const_eval(&args[4]).map(|v| v.to_number());
        let len_const = if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
            crate::generate::const_eval(&args[0]),
            crate::generate::const_eval(&args[1]),
            crate::generate::const_eval(&args[2]),
            crate::generate::const_eval(&args[3]),
        ) {
            let dx = x2.to_number() - x1.to_number();
            let dy = y2.to_number() - y1.to_number();
            Some((dx * dx + dy * dy).sqrt())
        } else {
            None
        };
        if width_const.is_some_and(|width| width <= 0.0) || len_const == Some(0.0) {
            return Vec::new();
        }
        let entry = track.clone();
        let build_weighted = |g: &mut Gen<'a>, track: &mut Track| -> Vec<SStmt> {
            let mut stmts: Vec<SStmt> = Vec::new();
            stmts.push(g.set_temp_pub(&ang_t, s_math(MathOp::Atan, s_div(w.clone(), len.clone()))));
            stmts.push(g.set_temp_pub(
                &dir_t,
                direction_s(x1.clone(), y1.clone(), x2.clone(), y2.clone()),
            ));
            stmts.push(g.set_temp_pub(
                &hyp_t,
                s_math(
                    MathOp::Sqrt,
                    s_add(s_mul(w.clone(), w.clone()), s_mul(len.clone(), len.clone())),
                ),
            ));
            let a1 = g.gen_arc(
                ctx,
                track,
                x1.clone(),
                y1.clone(),
                s_sub(dir_t.clone(), ang_t.clone()),
                s_add(dir_t.clone(), ang_t.clone()),
                SExpr::Num(0.0),
                hyp_t.clone(),
                &hp,
                &no_cam,
            );
            stmts.extend(a1);
            let a2 = g.gen_arc(
                ctx,
                track,
                x2.clone(),
                y2.clone(),
                s_sub(s_add(dir_t.clone(), SExpr::Num(180.0)), ang_t.clone()),
                s_add(s_add(dir_t.clone(), SExpr::Num(180.0)), ang_t.clone()),
                SExpr::Num(0.0),
                hyp_t,
                &hp,
                &no_cam,
            );
            stmts.extend(a2);
            stmts
        };
        let build_shadow = |g: &mut Gen<'a>, track: &mut Track| -> Vec<SStmt> {
            g.needs.shadow = true;
            let mut stmts: Vec<SStmt> = vec![g.set_temp_pub(
                &dir_t,
                direction_s(x1.clone(), y1.clone(), x2.clone(), y2.clone()),
            )];
            stmts.push(g.set_temp_pub(
                &ghost_t,
                s_mul(
                    s_lt(w.clone(), SExpr::Num(5.0)),
                    s_mul(s_sub(SExpr::Num(5.0), w.clone()), SExpr::Num(20.0)),
                ),
            ));
            stmts.push(g.set_temp_pub(
                &cnt_t,
                s_math(
                    MathOp::Ceiling,
                    s_div(
                        len.clone(),
                        s_mul(s_add(w.clone(), SExpr::Num(5.0)), SExpr::Num(0.5)),
                    ),
                ),
            ));
            stmts.push(g.set_temp_pub(&t_t, SExpr::Num(0.0)));
            let stamp_x = s_add(x1.clone(), s_mul(dx_t.clone(), t_t.clone()));
            let stamp_y = s_add(y1.clone(), s_mul(dy_t.clone(), t_t.clone()));
            let overrides = EffectOverride {
                brightness: Some(SExpr::Num(0.0)),
                ghost: Some(ghost_t.clone()),
                ..EffectOverride::default()
            };
            let stamp = g.stamp_queue_core(
                ctx,
                track,
                (
                    stamp_x,
                    stamp_y,
                    SExpr::Num(90.0),
                    s_add(w.clone(), SExpr::Num(5.0)),
                ),
                SExpr::Text("Tools//Shadow".to_owned()),
                &no_cam,
                &FlagSpec::konst(true),
                &overrides,
            );
            let mut body = stamp;
            body.push(g.set_temp_pub(
                &t_t,
                s_add(t_t.clone(), s_div(SExpr::Num(1.0), cnt_t.clone())),
            ));
            stmts.push(SStmt::Repeat {
                times: s_add(cnt_t.clone(), SExpr::Num(1.0)),
                body,
            });
            stmts
        };
        let build_normal = |g: &mut Gen<'a>, track: &mut Track| -> Vec<SStmt> {
            g.needs.line = true;
            if g.suppress_shape_needs == 0 {
                match static_line_level {
                    Some(Some(level)) => {
                        g.needs.line_levels.insert(level);
                    }
                    Some(None) => {}
                    None => g.needs.line_all = true,
                }
            }
            let mut stmts: Vec<SStmt> = vec![g.set_temp_pub(
                &n_t,
                s_math(
                    MathOp::Floor,
                    s_mul(
                        s_math(MathOp::Log, s_div(len.clone(), w.clone())),
                        SExpr::Num(LOG2_10),
                    ),
                ),
            )];
            stmts.push(SStmt::If {
                cond: s_lt(n_t.clone(), SExpr::Num(-9.0)),
                then: vec![g.set_temp_pub(&n_t, SExpr::Num(-9.0))],
                els: Vec::new(),
            });
            let mut inner: Vec<SStmt> = vec![g.set_temp_pub(
                &f_t,
                s_div(
                    s_mul(
                        w.clone(),
                        s_math(
                            MathOp::Exp,
                            s_mul(
                                SExpr::Num(std::f64::consts::LN_2),
                                s_sub(n_t.clone(), SExpr::Num(1.0)),
                            ),
                        ),
                    ),
                    len.clone(),
                ),
            )];
            inner.push(g.set_temp_pub(&dxf_t, s_mul(dx_t.clone(), f_t.clone())));
            inner.push(g.set_temp_pub(&dyf_t, s_mul(dy_t.clone(), f_t.clone())));
            inner.push(g.set_temp_pub(
                &ang_t,
                s_math(MathOp::Atan, s_div(dx_t.clone(), dy_t.clone())),
            ));
            inner.push(g.set_temp_pub(&w2_t, w.clone()));
            inner.push(SStmt::If {
                cond: s_gt(n_t.clone(), SExpr::Num(5.0)),
                then: vec![g.set_temp_pub(
                    &w2_t,
                    s_mul(
                        w2_t.clone(),
                        s_math(
                            MathOp::Exp,
                            s_mul(
                                SExpr::Num(std::f64::consts::LN_2),
                                s_sub(n_t.clone(), SExpr::Num(5.0)),
                            ),
                        ),
                    ),
                )],
                els: Vec::new(),
            });
            let costume_s = s_join(SExpr::Text("Shapes//Line".to_owned()), n_t.clone());
            let s1 = g.hsva_stamp(
                ctx,
                track,
                (
                    s_add(x1.clone(), dxf_t.clone()),
                    s_add(y1.clone(), dyf_t.clone()),
                    ang_t.clone(),
                    w2_t.clone(),
                ),
                costume_s.clone(),
                &hp,
                &no_cam,
                &no_hue,
                None,
            );
            inner.extend(s1);
            let s2 = g.hsva_stamp(
                ctx,
                track,
                (
                    s_sub(x2.clone(), dxf_t.clone()),
                    s_sub(y2.clone(), dyf_t.clone()),
                    ang_t.clone(),
                    w2_t.clone(),
                ),
                costume_s,
                &hp,
                &no_cam,
                &no_hue,
                None,
            );
            inner.extend(s2);
            stmts.push(SStmt::If {
                cond: s_lt(n_t.clone(), SExpr::Num(10.0)),
                then: inner,
                els: Vec::new(),
            });
            stmts
        };

        let branch_stmts = match (weighted.konst, shadow_flag.konst) {
            (Some(true), _) => build_weighted(self, track),
            (Some(false), Some(true)) => build_shadow(self, track),
            (Some(false), Some(false)) => build_normal(self, track),
            _ => {
                let mut weighted_track = entry.clone();
                let w_stmts = build_weighted(self, &mut weighted_track);
                let mut shadow_track = entry.clone();
                let s_stmts = build_shadow(self, &mut shadow_track);
                let mut normal_track = entry.clone();
                let n_stmts = build_normal(self, &mut normal_track);
                let merged1 = Track::merge(&weighted_track, &shadow_track);
                *track = Track::merge(&merged1, &normal_track);
                vec![SStmt::If {
                    cond: weighted.expr.clone(),
                    then: w_stmts,
                    els: vec![SStmt::If {
                        cond: shadow_flag.expr.clone(),
                        then: s_stmts,
                        els: n_stmts,
                    }],
                }]
            }
        };
        let mut conditions = Vec::new();
        if width_const.is_none() {
            conditions.push(s_gt(w.clone(), SExpr::Num(0.0)));
        }
        if len_const.is_none() {
            conditions.push(s_not(s_eq(len.clone(), SExpr::Num(0.0))));
        }
        if conditions.is_empty() {
            out.extend(branch_stmts);
        } else {
            let mut iter = conditions.into_iter();
            let mut cond = iter.next().expect("condition is missing");
            for part in iter {
                cond = s_and(cond, part);
            }
            out.push(SStmt::If {
                cond,
                then: branch_stmts,
                els: Vec::new(),
            });
        }
        out
    }

    fn gen_bezier(&mut self, args: &[Expr], outputs: &[Output], ctx: &Ctx) -> Vec<SStmt> {
        let t_s = self.lower_ez(&args[1], ctx);
        let points_s = self.lower_ez(&args[0], ctx);
        let mut out = Vec::new();
        let (mut first, x_result) = self.bezier_runtime(points_s.clone(), t_s.clone(), 0.0);
        out.append(&mut first);
        out.extend(self.write_output(ctx, outputs, 0, x_result));
        let (mut second, y_result) = self.bezier_runtime(points_s, t_s, 1.0);
        out.append(&mut second);
        out.extend(self.write_output(ctx, outputs, 1, y_result));
        out
    }

    fn bezier_runtime(
        &mut self,
        points_s: SExpr,
        t_s: SExpr,
        selector: f64,
    ) -> (Vec<SStmt>, SExpr) {
        let (list_id, list_name) = self.temp_list_pub("bz_list", "~bz_list");
        let tok = self.temp("bz_tok", "~bz_tok", false);
        let i_var = self.temp("bz_i", "~bz_i", true);
        let n_var = self.temp("bz_n", "~bz_n", true);
        let letter = |index: SExpr, points: &SExpr| SExpr::Binary {
            op: ez_core::BinaryOp::LetterOf,
            a: Box::new(index),
            b: Box::new(points.clone()),
        };
        let mut out: Vec<SStmt> = vec![
            SStmt::ClearList {
                id: list_id.clone(),
                name: list_name.clone(),
            },
            self.set_temp_pub(&tok, SExpr::Text(String::new())),
            self.set_temp_pub(&i_var, SExpr::Num(0.0)),
        ];
        out.push(SStmt::Repeat {
            times: s_length(points_s.clone()),
            body: vec![
                self.set_temp_pub(&i_var, s_add(i_var.clone(), SExpr::Num(1.0))),
                SStmt::If {
                    cond: s_eq(
                        letter(i_var.clone(), &points_s),
                        SExpr::Text(",".to_owned()),
                    ),
                    then: vec![
                        SStmt::AddToList {
                            id: list_id.clone(),
                            name: list_name.clone(),
                            item: tok.clone(),
                        },
                        self.set_temp_pub(&tok, SExpr::Text(String::new())),
                    ],
                    els: vec![
                        self.set_temp_pub(
                            &tok,
                            s_join(tok.clone(), letter(i_var.clone(), &points_s)),
                        ),
                    ],
                },
            ],
        });
        // x と y は交互に並ぶ。selector=0 は奇数番目、1 は偶数番目。
        let (list2_id, list2_name) = self.temp_list_pub("bz_list2", "~bz_list2");
        out.push(SStmt::ClearList {
            id: list2_id.clone(),
            name: list2_name.clone(),
        });
        out.push(self.set_temp_pub(&i_var, SExpr::Num(0.0)));
        out.push(SStmt::Repeat {
            times: SExpr::ListLen {
                id: list_id.clone(),
                name: list_name.clone(),
            },
            body: vec![
                self.set_temp_pub(&i_var, s_add(i_var.clone(), SExpr::Num(1.0))),
                SStmt::If {
                    cond: s_eq(
                        s_mod(s_add(i_var.clone(), SExpr::Num(selector)), SExpr::Num(2.0)),
                        SExpr::Num(1.0),
                    ),
                    then: vec![SStmt::AddToList {
                        id: list2_id.clone(),
                        name: list2_name.clone(),
                        item: SExpr::ListItem {
                            id: list_id.clone(),
                            name: list_name.clone(),
                            index: Box::new(i_var.clone()),
                        },
                    }],
                    els: Vec::new(),
                },
            ],
        });
        let list_id = list2_id;
        let list_name = list2_name;
        out.push(self.set_temp_pub(&i_var, SExpr::Num(0.0)));
        out.push(self.set_temp_pub(
            &n_var,
            s_sub(
                SExpr::ListLen {
                    id: list_id.clone(),
                    name: list_name.clone(),
                },
                SExpr::Num(1.0),
            ),
        ));
        let item = |index: SExpr, list_id: &str, list_name: &str| SExpr::ListItem {
            id: list_id.to_owned(),
            name: list_name.to_owned(),
            index: Box::new(index),
        };
        out.push(SStmt::Repeat {
            times: n_var.clone(),
            body: vec![
                SStmt::Repeat {
                    times: n_var.clone(),
                    body: vec![
                        self.set_temp_pub(&i_var, s_add(i_var.clone(), SExpr::Num(1.0))),
                        SStmt::AddToList {
                            id: list_id.clone(),
                            name: list_name.clone(),
                            item: s_add(
                                s_mul(
                                    s_sub(SExpr::Num(1.0), t_s.clone()),
                                    item(i_var.clone(), &list_id, &list_name),
                                ),
                                s_mul(
                                    t_s.clone(),
                                    item(
                                        s_add(i_var.clone(), SExpr::Num(1.0)),
                                        &list_id,
                                        &list_name,
                                    ),
                                ),
                            ),
                        },
                    ],
                },
                self.set_temp_pub(&i_var, s_add(i_var.clone(), SExpr::Num(1.0))),
                self.set_temp_pub(&n_var, s_sub(n_var.clone(), SExpr::Num(1.0))),
            ],
        });
        let result = item(SExpr::Text("last".to_owned()), &list_id, &list_name);
        (out, result)
    }
}

pub enum ResolvedKind {
    Var,
    List { id: String, name: String },
    Arg,
    Invalid,
}

fn resolved_is_list(r: &ResolvedKind) -> bool {
    matches!(r, ResolvedKind::List { .. })
}
