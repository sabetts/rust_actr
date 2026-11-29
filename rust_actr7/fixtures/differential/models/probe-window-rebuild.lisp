(clear-all)

(define-model probe-window-rebuild
  (sgp :seed (100 0) :v nil :esc t)

  (chunk-type probe-goal state)
  (add-dm (start isa probe-goal state start))
  (goal-focus start)

  (p find-location
    =goal>
      isa probe-goal
      state start
    ==>
    +visual-location>
      :attended nil
    =goal>
      state found))
