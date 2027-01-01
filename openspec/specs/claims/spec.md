# claims Specification

## Purpose

Claims let one person or agent at a time take a task to work on. This covers when a task's blockers stop it being claimed, and how to claim it on top of work that is still in review.

## Requirements

### Requirement: A blocked task is refused to a plain claim
The system SHALL refuse a claim that isn't stacked with the error `blocked_by` while the task has an unfinished blocker, and SHALL leave the task unchanged. A blocker is unfinished unless it is `done`, `cancelled` or deleted. The error SHALL list every unfinished blocker.

#### Scenario: Blocker not started
- **GIVEN** A blocks B, and A is `open`
- **WHEN** an agent claims B
- **THEN** the claim is refused with `blocked_by`, listing A
- **AND** B stays `open` and unclaimed

#### Scenario: Blocker in review
- **GIVEN** A blocks B, and A is `in_review`
- **WHEN** an agent claims B without asking for a stacked claim
- **THEN** the claim is refused with `blocked_by`, listing A

#### Scenario: Blockers finished
- **GIVEN** B's only blockers are `done` or `cancelled`
- **WHEN** an agent claims B
- **THEN** the agent holds B, and B is `in_progress`

### Requirement: A stacked claim builds on work in review
The system SHALL let a claim that asks to be stacked go ahead when every unfinished blocker of the task is `in_review` or `approved`. The dependencies SHALL stay in place. Every other rule for claiming a task SHALL still apply.

#### Scenario: Next layer of a stack
- **GIVEN** A blocks B, A is `in_review` and B is `open`
- **WHEN** an agent makes a stacked claim on B
- **THEN** the agent holds B, and B is `in_progress`
- **AND** A still blocks B

#### Scenario: Approved but not merged
- **GIVEN** A blocks B, and A is `approved`
- **WHEN** an agent makes a stacked claim on B
- **THEN** the agent holds B

#### Scenario: Blocker with changes requested
- **GIVEN** A blocks B, and A is `in_review` with changes requested that nobody has claimed
- **WHEN** an agent makes a stacked claim on B
- **THEN** the agent holds B

#### Scenario: Rework of an upper layer
- **GIVEN** A blocks B, A is `in_review`, and B is `in_review` with changes requested
- **WHEN** an agent makes a stacked claim on B
- **THEN** the agent holds B, and B is `in_progress`

#### Scenario: Nothing to stack on
- **GIVEN** B has no unfinished blockers
- **WHEN** an agent makes a stacked claim on B
- **THEN** the claim goes ahead as a plain claim would

#### Scenario: Held by someone else
- **GIVEN** A blocks B, A is `in_review`, and another agent holds B
- **WHEN** an agent makes a stacked claim on B
- **THEN** the claim is refused with `claim_held`

### Requirement: A stacked claim is refused while a blocker isn't up for review
The system SHALL refuse a stacked claim with `blocked_by` when any unfinished blocker is in a status other than `in_review` or `approved`, and SHALL leave the task unchanged. The error SHALL list only the blockers in those other statuses.

#### Scenario: One of two blockers in the way
- **GIVEN** A and C block B, A is `in_review` and C is `open`
- **WHEN** an agent makes a stacked claim on B
- **THEN** the claim is refused with `blocked_by`, listing C and not A

#### Scenario: Lower layer being reworked
- **GIVEN** A blocks B, and A went from `in_review` to `in_progress` when someone claimed its rework
- **WHEN** an agent makes a stacked claim on B
- **THEN** the claim is refused with `blocked_by`, listing A

### Requirement: The refusal says when stacking would work
The message of a `blocked_by` refusal SHALL give the status of each blocker it lists. When a plain claim is refused and a stacked claim would get past every blocker, the message SHALL also say how to make one. Otherwise it SHALL NOT mention stacking.

#### Scenario: Every blocker is up for review
- **GIVEN** A blocks B, and A is `in_review`
- **WHEN** an agent's plain claim on B is refused
- **THEN** the message names A as `in_review` and says how to claim B stacked

#### Scenario: Stacking wouldn't help
- **GIVEN** A and C block B, A is `in_review` and C is `open`
- **WHEN** an agent's plain claim on B is refused
- **THEN** the message gives both statuses and doesn't mention stacking

### Requirement: Blockers outside the token's scope stay hidden
A blocker outside the token's projects SHALL count towards a claim as any other blocker does. A refusal SHALL show it only as `(out of scope)`, without its key or status, and SHALL NOT mention stacking when it lists one.

#### Scenario: Plain claim behind a hidden blocker
- **GIVEN** A blocks B, A is `in_review`, and A is outside the token's scope
- **WHEN** an agent with that token makes a plain claim on B
- **THEN** the refusal shows `(out of scope)`, with no status and no mention of stacking

#### Scenario: Stacked claim past a hidden blocker
- **GIVEN** A blocks B, A is `in_review`, and A is outside the token's scope
- **WHEN** an agent with that token makes a stacked claim on B
- **THEN** the agent holds B

### Requirement: The holder can claim again whatever the blockers do
The system SHALL extend the lease when the holder of a live claim claims the same task again, without checking the task's blockers. Once the claim has been released or has expired, the blockers SHALL be checked again.

#### Scenario: Lower layer goes back to rework
- **GIVEN** an agent holds B from a stacked claim, and its blocker A has since moved to `in_progress`
- **WHEN** the agent claims B again, stacked or not
- **THEN** its lease on B is extended

#### Scenario: Lease expired
- **GIVEN** an agent's stacked claim on B has expired, and its blocker A is still `in_review`
- **WHEN** the agent makes a plain claim on B
- **THEN** the claim is refused with `blocked_by`

### Requirement: Stacking leaves the ready queue alone
The ready queue SHALL leave out every task with an unfinished blocker, including one that a stacked claim could take.

#### Scenario: Next layer isn't offered
- **GIVEN** A blocks B, A is `in_review` and B is `open`
- **WHEN** an agent lists ready tasks
- **THEN** B isn't in the list

### Requirement: Every client can make a stacked claim
The CLI, the REST API and the MCP `claim` tool SHALL each offer a stacked claim, and a claim SHALL be plain unless it asks to be stacked.

#### Scenario: CLI
- **WHEN** someone runs `trailhead claim B --stacked`
- **THEN** a stacked claim is made on B

#### Scenario: REST
- **WHEN** a client sends `{"stacked": true}` to `POST /v1/tasks/B/claim`
- **THEN** a stacked claim is made on B

#### Scenario: MCP
- **WHEN** an agent calls the `claim` tool with `stacked` set to true
- **THEN** a stacked claim is made on B

#### Scenario: Request that doesn't mention stacking
- **WHEN** a client claims B with an empty body or only a `ttl`
- **THEN** a plain claim is made on B
