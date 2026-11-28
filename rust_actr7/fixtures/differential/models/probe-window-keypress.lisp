(clear-all)

(define-model probe-window-keypress
  (sgp :seed (100 0) :v nil :esc t)

  (chunk-type probe-goal step)
  (add-dm (start isa probe-goal step start))
  (goal-focus start)

  (p find-letter
    =goal>
      isa probe-goal
      step start
    ==>
    +visual-location>
      :attended nil
    =goal>
      step find-location)

  (p attend-letter
    =goal>
      isa probe-goal
      step find-location
    =visual-location>
    ?visual>
      state free
    ==>
    +visual>
      cmd move-attention
      screen-pos =visual-location
    =goal>
      step attend)

  (p press-letter
    =goal>
      isa probe-goal
      step attend
    =visual>
      value =letter
    ?manual>
      state free
    ==>
    +manual>
      cmd press-key
      key =letter
    =goal>
      step done))
