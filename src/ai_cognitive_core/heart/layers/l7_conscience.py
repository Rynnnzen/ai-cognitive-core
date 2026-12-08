from ai_cognitive_core.schemas import ConscienceState, StimulusAppraisal


def evaluate_conscience(
    conscience: ConscienceState,
    appraisal: StimulusAppraisal,
    user_text: str = "",
) -> ConscienceState:
    """Emosi refleksi sosial murni (guilt & shame).

    v0.7.0: tidak ada lagi filter kata kunci atau override blokir di sini —
    modul ini hanya memodelkan perasaan bersalah/malu sebagai state emosi,
    berdasarkan appraisal. Keputusan keamanan/batasan sepenuhnya diserahkan
    ke LLM pemanggil. Argumen user_text dipertahankan demi kompatibilitas
    pemanggil lama (tidak dipakai).
    """
    guilt = conscience.guilt
    shame = conscience.shame

    if appraisal.causal_agency == "self" and appraisal.goal_conduciveness < -0.2:
        guilt = min(1.0, round(guilt + 0.25, 4))
    else:
        guilt = max(0.0, round(guilt - 0.08, 4))

    if appraisal.norm_compatibility < -0.5 and appraisal.causal_agency == "self":
        shame = min(1.0, round(shame + 0.20, 4))
    else:
        shame = max(0.0, round(shame - 0.06, 4))

    return ConscienceState(guilt=guilt, shame=shame)
