# Documentation guide

## Where should my document go?

The docs folder structure for this project is the following, with
explanations of what belongs in each section:

- **documentation-guide**: meta information about writing documentation
  for this repository
- **explanation**: understanding-oriented discussion — game design,
  architecture rationale, how a subsystem works and why, ideas backlog
  - **explanation/research/**: dated research notes (`YYYY-MM-topic.md`),
    with sources; the evidence behind a plan or a design decision
- **how-to-guides**: goal-oriented directions addressing a specific goal
  or problem (running the stack, creating an admin hash, running checks)
- **reference**: technical description of how specific things work —
  the fixed contracts (API, DB, events, storage, config, domain, client)
  under `reference/contracts/`
- **tutorials**: learning-oriented experiences to get you up to speed
- **plans**: sequenced implementation plans under `plans/vX/{wip,done}`,
  with the shared conventions and a progress log per version

Rules of thumb:

- A procedure ("do X") is a how-to; a description ("X is shaped like Y") is
  reference; a reason ("why X") is explanation.
- Contracts are binding. Change them only through a plan that says so.
- Link with relative paths and keep links working (a plan under
  `plans/v1/wip/` reaches contracts at `../../../reference/contracts/`).
- Short operational notes that belong to one crate or service stay in that
  directory's `README.md`; link to them from a how-to.
