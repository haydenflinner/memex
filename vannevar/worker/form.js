import definition from '../src/data/waitlist.json' with { type: 'json' };

/** @typedef {{name: string, type: string, required: boolean, max: number, label: string, placeholder: string}} Field */
/** @type {{fields: Field[], personas: {value: string, label: string}[]}} */
export const waitlistForm = definition;
export const field = (name) => waitlistForm.fields.find((f) => f.name === name);
const EMAIL = /^[^\s@<>"\x00-\x1f\x7f]{1,64}@[^\s@<>"\x00-\x1f\x7f]{1,251}\.[A-Za-z0-9-]{2,63}$/;
export const validEmail = (value) => typeof value === 'string' && value.length <= field('email').max && EMAIL.test(value);

/** @returns {{email: string, persona: string, wants: string, source: string} | null} */
export function submission(form) {
    for (const f of waitlistForm.fields) {
        const value = form.get(f.name);
        if (value !== null && typeof value !== 'string') return null;
        if (f.required && !value?.trim()) return null;
        if (f.max && value?.trim().length > f.max) return null;
    }
    const email = String(form.get('email') || '').trim().toLowerCase();
    if (!validEmail(email)) return null;
    const p = String(form.get('persona') || '');
    if (p && !waitlistForm.personas.some((r) => r.value === p)) return null;
    return { email, persona: p, wants: String(form.get('wants') || '').trim(), source: '/' };
}

export function notification(row, env) {
    return {
        to: env.FORM_TO,
        from: env.FORM_FROM,
        replyTo: row.email,
        subject: 'Vannevar Memex newsletter',
        text: `A person joined the Vannevar Memex newsletter.\n\nEmail: ${row.email}\nI am: ${row.persona || '(not supplied)'}\nWhat I want to make:\n${row.wants || '(not supplied)'}\n`,
    };
}
